//! Descriptor heaps with a free-list slot allocator.

use tarn_core::{Error, Result};
use windows::Win32::Graphics::Direct3D12::*;

use crate::util::{device_error, set_name};

/// One descriptor heap and the bookkeeping for which of its slots are in use.
pub(crate) struct DescriptorHeap {
    pub(crate) heap: ID3D12DescriptorHeap,
    cpu_start: usize,
    stride: usize,
    capacity: u32,
    next: u32,
    free: Vec<u32>,
    name: &'static str,
}

impl DescriptorHeap {
    pub(crate) fn new(
        device: &ID3D12Device5,
        kind: D3D12_DESCRIPTOR_HEAP_TYPE,
        capacity: u32,
        shader_visible: bool,
        name: &'static str,
    ) -> Result<Self> {
        let desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: kind,
            NumDescriptors: capacity,
            Flags: if shader_visible {
                D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE
            } else {
                D3D12_DESCRIPTOR_HEAP_FLAG_NONE
            },
            NodeMask: 0,
        };
        // SAFETY: plain Direct3D calls on a live device with a valid description.
        let (heap, cpu_start, stride) = unsafe {
            let heap: ID3D12DescriptorHeap =
                device.CreateDescriptorHeap(&desc).map_err(device_error("descriptor heap"))?;
            let start = heap.GetCPUDescriptorHandleForHeapStart().ptr;
            (heap, start, device.GetDescriptorHandleIncrementSize(kind) as usize)
        };
        set_name(&heap, name);
        Ok(Self { heap, cpu_start, stride, capacity, next: 0, free: Vec::new(), name })
    }

    /// Reserves a slot and returns its index.
    pub(crate) fn allocate(&mut self) -> Result<u32> {
        if let Some(index) = self.free.pop() {
            return Ok(index);
        }
        if self.next == self.capacity {
            return Err(Error::Device(format!(
                "the {} descriptor heap is full ({} descriptors)",
                self.name, self.capacity
            )));
        }
        self.next += 1;
        Ok(self.next - 1)
    }

    /// Returns a slot to the heap. The caller guarantees the GPU no longer uses it.
    pub(crate) fn release(&mut self, index: u32) {
        debug_assert!(index < self.next);
        self.free.push(index);
    }

    /// The CPU handle of a slot, for creating a view into it.
    pub(crate) fn cpu(&self, index: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.cpu_start + index as usize * self.stride }
    }

    /// Number of slots currently in use.
    pub(crate) fn used(&self) -> u32 {
        self.next - self.free.len() as u32
    }
}
