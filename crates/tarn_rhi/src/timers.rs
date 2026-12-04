//! GPU timing with timestamp queries.

use std::ffi::c_void;

use tarn_core::Result;
use windows::Win32::Graphics::Direct3D12::*;

use crate::device::FRAMES_IN_FLIGHT;
use crate::util::*;

/// Maximum number of timed scopes per frame.
const MAX_SCOPES: usize = 128;

/// The measured GPU time of one scope in a finished frame.
#[derive(Clone, Debug, PartialEq)]
pub struct GpuTiming {
    /// The name given to [`Device::begin_scope`](crate::Device::begin_scope).
    pub name: &'static str,
    /// Nesting depth: 0 for top-level scopes.
    pub depth: u32,
    /// GPU time in milliseconds.
    pub milliseconds: f32,
}

/// An open GPU scope; pass it back to [`Device::end_scope`](crate::Device::end_scope).
#[derive(Debug)]
#[must_use = "a scope must be ended with Device::end_scope"]
pub struct GpuScope(pub(crate) Option<u32>);

/// Timestamp-query bookkeeping. Each frame slot owns a range of the query
/// heap; results are read when the slot is recycled, two frames later.
pub(crate) struct Timers {
    heap: ID3D12QueryHeap,
    readback: ID3D12Resource,
    ticks_per_ms: f64,
    scopes: [Vec<(&'static str, u32)>; FRAMES_IN_FLIGHT],
    resolved: [bool; FRAMES_IN_FLIGHT],
    depth: u32,
    pub(crate) results: Vec<GpuTiming>,
}

impl Timers {
    pub(crate) fn new(device: &ID3D12Device5, queue: &ID3D12CommandQueue) -> Result<Self> {
        let queries = (FRAMES_IN_FLIGHT * MAX_SCOPES * 2) as u32;
        let mut heap: Option<ID3D12QueryHeap> = None;
        let mut readback: Option<ID3D12Resource> = None;
        // SAFETY: valid descriptions; out pointers refer to locals.
        let frequency = unsafe {
            device
                .CreateQueryHeap(
                    &D3D12_QUERY_HEAP_DESC {
                        Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                        Count: queries,
                        NodeMask: 0,
                    },
                    &mut heap,
                )
                .map_err(device_error("creating the timestamp query heap"))?;
            device
                .CreateCommittedResource(
                    &heap_properties(D3D12_HEAP_TYPE_READBACK),
                    D3D12_HEAP_FLAG_NONE,
                    &buffer_resource_desc(u64::from(queries) * 8, D3D12_RESOURCE_FLAG_NONE),
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    None,
                    &mut readback,
                )
                .map_err(device_error("creating the timestamp readback buffer"))?;
            queue.GetTimestampFrequency().unwrap_or(1)
        };
        Ok(Self {
            heap: heap.expect("CreateQueryHeap succeeded"),
            readback: readback.expect("CreateCommittedResource succeeded"),
            ticks_per_ms: frequency as f64 / 1000.0,
            scopes: Default::default(),
            resolved: [false; FRAMES_IN_FLIGHT],
            depth: 0,
            results: Vec::new(),
        })
    }

    pub(crate) fn begin(
        &mut self,
        list: &ID3D12GraphicsCommandList6,
        slot: usize,
        name: &'static str,
    ) -> GpuScope {
        let index = self.scopes[slot].len();
        if index == MAX_SCOPES {
            return GpuScope(None);
        }
        self.scopes[slot].push((name, self.depth));
        self.depth += 1;
        let query = (slot * MAX_SCOPES + index) as u32 * 2;
        // SAFETY: the query index is within the heap.
        unsafe { list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, query) };
        GpuScope(Some(index as u32))
    }

    pub(crate) fn end(&mut self, list: &ID3D12GraphicsCommandList6, slot: usize, scope: GpuScope) {
        let Some(index) = scope.0 else { return };
        self.depth = self.depth.saturating_sub(1);
        let query = (slot * MAX_SCOPES) as u32 * 2 + index * 2 + 1;
        // SAFETY: the query index is within the heap.
        unsafe { list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, query) };
    }

    /// Copies this frame's timestamps into the readback buffer. Called just
    /// before the frame is submitted.
    pub(crate) fn resolve(&mut self, list: &ID3D12GraphicsCommandList6, slot: usize) {
        self.depth = 0;
        let count = self.scopes[slot].len() as u32 * 2;
        self.resolved[slot] = count > 0;
        if count == 0 {
            return;
        }
        let first = (slot * MAX_SCOPES) as u32 * 2;
        // SAFETY: the range lies within the heap and the readback buffer.
        unsafe {
            list.ResolveQueryData(
                &self.heap,
                D3D12_QUERY_TYPE_TIMESTAMP,
                first,
                count,
                &self.readback,
                u64::from(first) * 8,
            );
        }
    }

    /// Reads the results of the frame that last used `slot`. Called once the
    /// GPU has finished that frame.
    pub(crate) fn collect(&mut self, slot: usize) {
        let scopes = std::mem::take(&mut self.scopes[slot]);
        if !std::mem::take(&mut self.resolved[slot]) {
            return;
        }
        let first = slot * MAX_SCOPES * 2;
        let range = D3D12_RANGE { Begin: first * 8, End: (first + scopes.len() * 2) * 8 };
        let mut ptr: *mut c_void = std::ptr::null_mut();
        // SAFETY: the readback buffer is mapped for reading over a range the
        // GPU has finished writing; values are copied out before unmapping.
        unsafe {
            if self.readback.Map(0, Some(&range), Some(&mut ptr)).is_err() {
                return;
            }
            let ticks = std::slice::from_raw_parts(ptr.cast::<u64>().add(first), scopes.len() * 2);
            self.results.clear();
            for (index, (name, depth)) in scopes.into_iter().enumerate() {
                let elapsed = ticks[index * 2 + 1].saturating_sub(ticks[index * 2]);
                self.results.push(GpuTiming {
                    name,
                    depth,
                    milliseconds: (elapsed as f64 / self.ticks_per_ms) as f32,
                });
            }
            self.readback.Unmap(0, Some(&D3D12_RANGE::default()));
        }
    }
}
