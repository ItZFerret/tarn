//! GPU memory for textures that are only ever sampled: placed in a few large
//! heaps instead of each getting its own allocation.
//!
//! Every committed resource is a separate allocation from the driver, at
//! least 64 KiB, and zeroed before use. Asset textures (hundreds of them,
//! many small) are always written completely by an upload before they are
//! read, so they need neither: textures created with exactly
//! `SAMPLED | UPLOADED` usage are placed in [`BLOCK_SIZE`] heaps, small ones
//! at 4 KiB alignment. Everything else (render targets, storage textures,
//! history copies, buffers) stays committed: some of it relies on starting
//! at zero.

use windows::Win32::Graphics::Direct3D12::*;

use tarn_core::Result;

use crate::util::device_error;

/// Size of one heap.
pub(crate) const BLOCK_SIZE: u64 = 64 << 20;

/// The free ranges of one heap, kept sorted and merged.
#[derive(Debug)]
pub(crate) struct Ranges {
    /// `(offset, size)` of every free range, by offset; neighbors never touch.
    free: Vec<(u64, u64)>,
}

impl Ranges {
    pub(crate) fn new(size: u64) -> Self {
        Self { free: vec![(0, size)] }
    }

    /// Takes `size` bytes at an offset that is a multiple of `align` (a
    /// power of two), from the first range they fit in.
    pub(crate) fn allocate(&mut self, size: u64, align: u64) -> Option<u64> {
        let (index, offset) = self.free.iter().enumerate().find_map(|(index, &(start, len))| {
            let offset = start.next_multiple_of(align);
            (offset + size <= start + len).then_some((index, offset))
        })?;
        let (start, len) = self.free[index];
        let end = start + len;
        // What is left on either side of the allocation stays free.
        let mut rest = Vec::with_capacity(2);
        if offset > start {
            rest.push((start, offset - start));
        }
        if offset + size < end {
            rest.push((offset + size, end - offset - size));
        }
        self.free.splice(index..=index, rest);
        Some(offset)
    }

    /// Gives back `size` bytes at `offset`, merging with free neighbors.
    pub(crate) fn release(&mut self, offset: u64, size: u64) {
        let index = self.free.partition_point(|&(start, _)| start < offset);
        self.free.insert(index, (offset, size));
        // Merge with the next range, then with the previous one.
        if index + 1 < self.free.len() && offset + size == self.free[index + 1].0 {
            self.free[index].1 += self.free[index + 1].1;
            self.free.remove(index + 1);
        }
        if index > 0 && self.free[index - 1].0 + self.free[index - 1].1 == offset {
            self.free[index - 1].1 += self.free[index].1;
            self.free.remove(index);
        }
    }

    /// Bytes not allocated.
    pub(crate) fn free_bytes(&self) -> u64 {
        self.free.iter().map(|&(_, len)| len).sum()
    }
}

/// Where a placed texture lives, to give its memory back.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placement {
    pub(crate) heap: usize,
    pub(crate) offset: u64,
    pub(crate) size: u64,
}

/// The heaps sampled textures are placed in.
pub(crate) struct TextureHeaps {
    heaps: Vec<(ID3D12Heap, Ranges)>,
}

/// How much memory the texture heaps hold, for logs and the overlay.
#[derive(Clone, Copy, Debug, Default)]
pub struct MemoryStats {
    /// Heaps allocated.
    pub heaps: usize,
    /// Bytes in those heaps.
    pub reserved: u64,
    /// Bytes holding textures.
    pub used: u64,
    /// Textures placed in them.
    pub textures: usize,
}

impl TextureHeaps {
    pub(crate) fn new() -> Self {
        Self { heaps: Vec::new() }
    }

    /// Finds room for `size` bytes aligned to `align`, adding a heap if no
    /// existing one has it. `None` if it is too large to place.
    pub(crate) fn allocate(
        &mut self,
        device: &ID3D12Device5,
        size: u64,
        align: u64,
    ) -> Result<Option<Placement>> {
        if size > BLOCK_SIZE / 2 {
            return Ok(None);
        }
        for (heap, (_, ranges)) in self.heaps.iter_mut().enumerate() {
            if let Some(offset) = ranges.allocate(size, align) {
                return Ok(Some(Placement { heap, offset, size }));
            }
        }
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: BLOCK_SIZE,
            Properties: D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            },
            Alignment: u64::from(D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT),
            // Everything placed here is written before it is read.
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES
                | D3D12_HEAP_FLAG_CREATE_NOT_ZEROED,
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: a valid heap description that outlives the call.
        unsafe { device.CreateHeap(&desc, &mut heap) }
            .map_err(device_error("creating a texture heap"))?;
        let heap = heap.expect("CreateHeap succeeded");
        let mut ranges = Ranges::new(BLOCK_SIZE);
        let offset = ranges.allocate(size, align).expect("a new heap fits half its size");
        self.heaps.push((heap, ranges));
        Ok(Some(Placement { heap: self.heaps.len() - 1, offset, size }))
    }

    pub(crate) fn heap(&self, placement: Placement) -> &ID3D12Heap {
        &self.heaps[placement.heap].0
    }

    /// Gives a placement's memory back. Only once the texture in it is gone.
    pub(crate) fn release(&mut self, placement: Placement) {
        self.heaps[placement.heap].1.release(placement.offset, placement.size);
    }

    pub(crate) fn stats(&self, textures: usize) -> MemoryStats {
        let reserved = self.heaps.len() as u64 * BLOCK_SIZE;
        let free: u64 = self.heaps.iter().map(|(_, ranges)| ranges.free_bytes()).sum();
        MemoryStats { heaps: self.heaps.len(), reserved, used: reserved - free, textures }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocations_are_aligned_and_disjoint() {
        let mut ranges = Ranges::new(1 << 20);
        let a = ranges.allocate(5000, 4096).unwrap();
        let b = ranges.allocate(70_000, 65536).unwrap();
        let c = ranges.allocate(100, 4096).unwrap();
        assert_eq!(a % 4096, 0);
        assert_eq!(b % 65536, 0);
        assert_eq!(c % 4096, 0);
        let mut spans = [(a, 5000), (b, 70_000), (c, 100)];
        spans.sort();
        for pair in spans.windows(2) {
            assert!(pair[0].0 + pair[0].1 <= pair[1].0, "{spans:?} overlap");
        }
        // The gap that 64 KiB alignment left behind is used by the small one.
        assert!(c < b);
    }

    #[test]
    fn released_ranges_merge_back_into_one() {
        let mut ranges = Ranges::new(1 << 20);
        let offsets: Vec<u64> = (0..8).map(|_| ranges.allocate(4096, 4096).unwrap()).collect();
        // Release out of order; neighbors merge either way.
        for &index in &[3, 1, 7, 0, 5, 2, 6, 4] {
            ranges.release(offsets[index], 4096);
        }
        assert_eq!(ranges.free, vec![(0, 1 << 20)]);
    }

    #[test]
    fn full_heap_refuses() {
        let mut ranges = Ranges::new(65536);
        assert!(ranges.allocate(65536, 65536).is_some());
        assert!(ranges.allocate(1, 1).is_none());
        ranges.release(0, 65536);
        assert_eq!(ranges.free_bytes(), 65536);
    }
}
