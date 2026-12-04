//! The graphics device: adapter selection, device creation, frame management,
//! and resource lifetime.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

use tarn_core::{Error, Handle, Pool, Result};
use tracing::{debug, error, info, warn};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows::core::{Interface, PCSTR, s};

use crate::descriptors::DescriptorHeap;
use crate::memory::{MemoryStats, Placement, TextureHeaps};
use crate::resource::*;
use crate::timers::Timers;
use crate::util::*;

/// The Agility SDK version Tarn is built against. `cargo xtask stage` copies the
/// matching `D3D12Core.dll` into a `D3D12` folder next to the executable.
pub const AGILITY_SDK_VERSION: u32 = 621;

/// How many frames the CPU may record ahead of the GPU.
pub(crate) const FRAMES_IN_FLIGHT: usize = 2;
/// Size of one page of per-frame upload memory.
const UPLOAD_PAGE_SIZE: u64 = 16 << 20;
/// Upload pages kept per frame slot once the frame is finished; extra pages
/// (from a burst of asset uploads) are released.
const UPLOAD_PAGES_KEPT: usize = 4;
/// Capacity of the bindless descriptor heap.
const BINDLESS_CAPACITY: u32 = 65_536;

/// Errors and corruption messages reported by the Direct3D debug layer since
/// the process started.
static DEBUG_ERRORS: AtomicU32 = AtomicU32::new(0);

/// Options for creating a [`Device`].
#[derive(Clone, Copy, Debug, Default)]
pub struct DeviceDesc {
    /// Enables the Direct3D debug layer. Messages are routed to the log, and
    /// errors are counted (see [`Device::debug_error_count`]). Slows rendering.
    pub debug_layer: bool,
}

/// What the device and adapter are capable of.
#[derive(Clone, Debug)]
pub struct Caps {
    /// The adapter's name, for example "AMD Radeon RX 9070 XT".
    pub adapter_name: String,
    /// PCI vendor id of the adapter (`0x1002` is AMD).
    pub vendor_id: u32,
    /// Dedicated video memory in bytes.
    pub video_memory: u64,
    /// Whether mesh shaders are available.
    pub mesh_shaders: bool,
    /// Whether the device was created from the bundled Agility SDK runtime
    /// (required by FSR frame generation) rather than the system runtime.
    pub agility_sdk: bool,
    /// Whether the Direct3D debug layer is validating this device.
    pub debug_layer: bool,
}

/// A deferred release: something the GPU may still be using this frame.
pub(crate) enum Garbage {
    Resource(#[allow(dead_code)] ID3D12Resource),
    Pipeline(#[allow(dead_code)] ID3D12PipelineState),
    Bindless(u32),
    Rtv(u32),
    Dsv(u32),
    /// Heap memory of a placed texture; deferred after its resource, so it
    /// is reused only once the texture is gone.
    Placement(Placement),
}

/// A page of CPU-writable memory the GPU can copy from.
struct UploadPage {
    resource: ID3D12Resource,
    ptr: *mut u8,
    size: u64,
    gpu_address: u64,
}

/// A piece of upload memory, valid until the frame it was allocated in is
/// submitted.
pub(crate) struct UploadAlloc {
    pub(crate) resource: ID3D12Resource,
    pub(crate) offset: u64,
    pub(crate) ptr: *mut u8,
    pub(crate) gpu_address: u64,
}

/// Per-frame state. A slot is reused once the GPU has finished the frame that
/// last used it.
struct FrameSlot {
    allocator: ID3D12CommandAllocator,
    fence_value: u64,
    pages: Vec<UploadPage>,
    page: usize,
    cursor: u64,
    garbage: Vec<Garbage>,
}

/// A GPU texture. Opaque: refer to it with a [`Handle<Texture>`] and ask the
/// [`Device`] about it.
pub struct Texture {
    pub(crate) resource: ID3D12Resource,
    pub(crate) desc: TextureDesc,
    pub(crate) state: D3D12_RESOURCE_STATES,
    pub(crate) srv: Option<u32>,
    pub(crate) uavs: Vec<u32>,
    pub(crate) rtv: Option<u32>,
    pub(crate) dsv: Option<u32>,
    /// Where in the texture heaps it was placed; `None` if committed.
    pub(crate) placement: Option<Placement>,
}

/// A GPU buffer. Opaque: refer to it with a [`Handle<Buffer>`].
pub struct Buffer {
    pub(crate) resource: ID3D12Resource,
    pub(crate) desc: BufferDesc,
    pub(crate) state: D3D12_RESOURCE_STATES,
    pub(crate) srv: Option<u32>,
    pub(crate) uav: Option<u32>,
    pub(crate) gpu_address: u64,
}

/// A compiled graphics or compute pipeline. Opaque: refer to it with a
/// [`Handle<Pipeline>`].
pub struct Pipeline {
    pub(crate) state: ID3D12PipelineState,
    pub(crate) name: String,
    /// Bytes of pass constants (`b2`) its shaders read; 0 if unknown or
    /// none. See [`Device::expect_pass_constants`].
    pub(crate) pass_constants: u32,
}

/// The graphics device.
///
/// A `Device` owns the Direct3D device, its command queue and one command list
/// that is always open for recording. Commands are recorded by calling methods
/// on the device (see the "Recording" methods) and sent to the GPU by
/// [`submit`](Device::submit), which also starts the next frame.
///
/// Resources are referred to by [`Handle`]s. Destroying a resource is always
/// safe: the device keeps it alive until the GPU has finished every frame that
/// could reference it.
///
/// The device is single-threaded.
pub struct Device {
    pub(crate) device: ID3D12Device5,
    pub(crate) dxgi: IDXGIFactory6,
    /// The GPU the device runs on, for memory budget queries.
    adapter: IDXGIAdapter4,
    pub(crate) queue: ID3D12CommandQueue,
    pub(crate) list: ID3D12GraphicsCommandList6,
    fence: ID3D12Fence,
    fence_event: HANDLE,
    last_signaled: u64,
    slots: Vec<FrameSlot>,
    slot: usize,
    frame_index: u64,

    pub(crate) bindless: DescriptorHeap,
    pub(crate) rtvs: DescriptorHeap,
    pub(crate) dsvs: DescriptorHeap,
    pub(crate) root_signature: ID3D12RootSignature,

    pub(crate) textures: Pool<Texture>,
    pub(crate) buffers: Pool<Buffer>,
    pub(crate) pipelines: Pool<Pipeline>,

    pub(crate) timers: Timers,
    pub(crate) frame_constants: u64,
    pub(crate) pass_constants: u64,
    /// Size in bytes of the pass constants last set.
    pub(crate) pass_constants_len: u32,
    /// The pipeline the next draw or dispatch uses.
    pub(crate) bound_pipeline: Option<Handle<Pipeline>>,
    /// Pipelines already reported for being given too few pass constants.
    pub(crate) reported_pipelines: std::collections::HashSet<Handle<Pipeline>>,
    caps: Caps,
    /// Heaps that sampled-only textures are placed in. Last, so it is
    /// dropped after every texture placed in it.
    texture_heaps: TextureHeaps,
}

impl Device {
    /// Creates a device on the fastest GPU in the system.
    ///
    /// Fails with [`Error::Unsupported`] if that GPU lacks hardware ray tracing
    /// (DXR 1.1), shader model 6.6 or fully bindless resource binding.
    pub fn new(desc: &DeviceDesc) -> Result<Self> {
        // SAFETY: creates the DXGI factory; no preconditions.
        let dxgi: IDXGIFactory6 = unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)) }
            .map_err(device_error("creating the DXGI factory"))?;
        let (adapter, adapter_desc) = pick_adapter(&dxgi)?;
        let name_len = adapter_desc.Description.iter().position(|&c| c == 0).unwrap_or(0);
        let adapter_name = String::from_utf16_lossy(&adapter_desc.Description[..name_len]);

        let (device, agility_sdk, debug_layer) = create_device(&adapter, desc.debug_layer)?;
        if debug_layer {
            install_message_callback(&device);
        }
        let mesh_shaders = check_features(&device, &adapter_name)?;

        let caps = Caps {
            adapter_name,
            vendor_id: adapter_desc.VendorId,
            video_memory: adapter_desc.DedicatedVideoMemory as u64,
            mesh_shaders,
            agility_sdk,
            debug_layer,
        };
        info!(
            adapter = %caps.adapter_name,
            vram_gb = caps.video_memory as f64 / (1u64 << 30) as f64,
            agility_sdk,
            debug_layer,
            "graphics device created"
        );

        // SAFETY: plain Direct3D object creation on the device just made, with
        // valid descriptions that outlive each call.
        let (queue, slots, list, fence, fence_event) = unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                    ..Default::default()
                })
                .map_err(device_error("creating the command queue"))?;
            set_name(&queue, "tarn main queue");
            let mut slots = Vec::new();
            for _ in 0..FRAMES_IN_FLIGHT {
                let allocator: ID3D12CommandAllocator = device
                    .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
                    .map_err(device_error("creating a command allocator"))?;
                slots.push(FrameSlot {
                    allocator,
                    fence_value: 0,
                    pages: Vec::new(),
                    page: 0,
                    cursor: 0,
                    garbage: Vec::new(),
                });
            }
            let list: ID3D12GraphicsCommandList6 = device
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &slots[0].allocator, None)
                .map_err(device_error("creating the command list"))?;
            set_name(&list, "tarn main list");
            let fence: ID3D12Fence = device
                .CreateFence(0, D3D12_FENCE_FLAG_NONE)
                .map_err(device_error("creating the frame fence"))?;
            let event = CreateEventW(None, false, false, None)
                .map_err(device_error("creating the fence event"))?;
            (queue, slots, list, fence, event)
        };

        let bindless = DescriptorHeap::new(
            &device,
            D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            BINDLESS_CAPACITY,
            true,
            "bindless",
        )?;
        let rtvs =
            DescriptorHeap::new(&device, D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1024, false, "rtv")?;
        let dsvs = DescriptorHeap::new(&device, D3D12_DESCRIPTOR_HEAP_TYPE_DSV, 256, false, "dsv")?;
        let root_signature = crate::pipeline::create_root_signature(&device)?;
        let timers = Timers::new(&device, &queue)?;

        let mut this = Self {
            device,
            dxgi,
            adapter,
            queue,
            list,
            fence,
            fence_event,
            last_signaled: 0,
            slots,
            slot: 0,
            frame_index: 0,
            bindless,
            rtvs,
            dsvs,
            root_signature,
            textures: Pool::new(),
            buffers: Pool::new(),
            pipelines: Pool::new(),
            timers,
            frame_constants: 0,
            pass_constants: 0,
            pass_constants_len: 0,
            bound_pipeline: None,
            reported_pipelines: std::collections::HashSet::new(),
            caps,
            texture_heaps: TextureHeaps::new(),
        };
        this.restore_state();
        Ok(this)
    }

    /// Capabilities of the device and adapter.
    pub fn caps(&self) -> &Caps {
        &self.caps
    }

    /// The number of frames submitted so far.
    pub fn frame_index(&self) -> u64 {
        self.frame_index
    }

    /// How many errors the Direct3D debug layer has reported since the process
    /// started. Always zero when the debug layer is off.
    pub fn debug_error_count(&self) -> u32 {
        DEBUG_ERRORS.load(Ordering::Relaxed)
    }

    /// Number of bindless descriptors in use.
    pub fn bindless_descriptors_used(&self) -> u32 {
        self.bindless.used()
    }

    // ---------------------------------------------------------------------
    // Frames
    // ---------------------------------------------------------------------

    /// Sends everything recorded so far to the GPU and starts recording the
    /// next frame.
    ///
    /// Blocks if the GPU is more than one frame behind.
    pub fn submit(&mut self) -> Result<()> {
        self.timers.resolve(&self.list, self.slot);
        // SAFETY: the list is open and owned by this device; the queue, fence
        // and allocators are live. The list is reset only after the allocator's
        // previous frame has finished on the GPU (waited for below).
        unsafe {
            self.list.Close().map_err(|e| self.removal_or(e, "closing the command list"))?;
            let list: ID3D12CommandList =
                self.list.cast().map_err(device_error("casting the command list"))?;
            self.queue.ExecuteCommandLists(&[Some(list)]);
            self.last_signaled += 1;
            self.queue
                .Signal(&self.fence, self.last_signaled)
                .map_err(|e| self.removal_or(e, "signaling the frame fence"))?;
            self.slots[self.slot].fence_value = self.last_signaled;

            self.frame_index += 1;
            self.slot = (self.slot + 1) % FRAMES_IN_FLIGHT;
            self.wait_for(self.slots[self.slot].fence_value)?;
            self.recycle(self.slot);

            let slot = &self.slots[self.slot];
            slot.allocator.Reset().map_err(device_error("resetting a command allocator"))?;
            self.list
                .Reset(&slot.allocator, None)
                .map_err(device_error("resetting the command list"))?;
        }
        self.restore_state();
        Ok(())
    }

    /// Submits, then waits until the GPU has finished all work and releases
    /// everything that was waiting to be destroyed.
    ///
    /// Use this after loading a batch of assets (to free upload memory) or
    /// before reading results back.
    pub fn flush(&mut self) -> Result<()> {
        self.submit()?;
        self.wait_for(self.last_signaled)?;
        for slot in 0..FRAMES_IN_FLIGHT {
            self.release_garbage(slot);
        }
        Ok(())
    }

    /// Re-applies the state every pass relies on: descriptor heap, root
    /// signature, primitive topology and the constant buffers.
    ///
    /// Called automatically at the start of each frame. Call it by hand after
    /// foreign code (such as FSR) has recorded into the command list.
    pub fn restore_state(&mut self) {
        // SAFETY: the list is open; the heap and root signature are live and
        // owned by this device.
        unsafe {
            self.list.SetDescriptorHeaps(&[Some(self.bindless.heap.clone())]);
            self.list.SetGraphicsRootSignature(&self.root_signature);
            self.list.SetComputeRootSignature(&self.root_signature);
            self.list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            if self.frame_constants != 0 {
                self.list.SetGraphicsRootConstantBufferView(1, self.frame_constants);
                self.list.SetComputeRootConstantBufferView(1, self.frame_constants);
            }
            if self.pass_constants != 0 {
                self.list.SetGraphicsRootConstantBufferView(2, self.pass_constants);
                self.list.SetComputeRootConstantBufferView(2, self.pass_constants);
            }
        }
    }

    fn wait_for(&self, value: u64) -> Result<()> {
        // SAFETY: the fence and event are live for the lifetime of the device.
        unsafe {
            if self.fence.GetCompletedValue() < value {
                self.fence
                    .SetEventOnCompletion(value, self.fence_event)
                    .map_err(|e| self.removal_or(e, "waiting for the GPU"))?;
                WaitForSingleObject(self.fence_event, INFINITE);
            }
        }
        Ok(())
    }

    /// Makes a finished frame slot ready for reuse.
    fn recycle(&mut self, slot: usize) {
        self.timers.collect(slot);
        self.release_garbage(slot);
        let slot = &mut self.slots[slot];
        slot.pages.truncate(UPLOAD_PAGES_KEPT);
        slot.page = 0;
        slot.cursor = 0;
        self.frame_constants = 0;
        self.pass_constants = 0;
        self.pass_constants_len = 0;
    }

    fn release_garbage(&mut self, slot: usize) {
        for item in std::mem::take(&mut self.slots[slot].garbage) {
            match item {
                Garbage::Resource(_) | Garbage::Pipeline(_) => {}
                Garbage::Bindless(index) => self.bindless.release(index),
                Garbage::Rtv(index) => self.rtvs.release(index),
                Garbage::Dsv(index) => self.dsvs.release(index),
                Garbage::Placement(placement) => self.texture_heaps.release(placement),
            }
        }
    }

    pub(crate) fn current_slot(&self) -> usize {
        self.slot
    }

    pub(crate) fn defer(&mut self, garbage: Garbage) {
        self.slots[self.slot].garbage.push(garbage);
    }

    /// Converts a failed call into `DeviceRemoved` if the device is gone.
    pub(crate) fn removal_or(&self, error: windows::core::Error, context: &str) -> Error {
        // SAFETY: plain query on a live device.
        let reason = unsafe { self.device.GetDeviceRemovedReason() };
        match reason {
            Ok(()) => Error::Device(format!("{context}: {error}")),
            Err(reason) => Error::DeviceRemoved(format!("{context}: {reason}")),
        }
    }

    // ---------------------------------------------------------------------
    // Upload memory
    // ---------------------------------------------------------------------

    /// Allocates per-frame upload memory.
    pub(crate) fn upload_alloc(&mut self, size: u64, align: u64) -> Result<UploadAlloc> {
        let size = size.max(1);
        if size > UPLOAD_PAGE_SIZE {
            // Too big for a page: give it its own buffer, released after the frame.
            let page = self.create_upload_page(size)?;
            let alloc = UploadAlloc {
                resource: page.resource.clone(),
                offset: 0,
                ptr: page.ptr,
                gpu_address: page.gpu_address,
            };
            self.defer(Garbage::Resource(page.resource));
            return Ok(alloc);
        }
        loop {
            let slot = &mut self.slots[self.slot];
            if let Some(page) = slot.pages.get(slot.page) {
                let offset = slot.cursor.next_multiple_of(align);
                if offset + size <= page.size {
                    slot.cursor = offset + size;
                    return Ok(UploadAlloc {
                        resource: page.resource.clone(),
                        offset,
                        // SAFETY: `offset + size` is within the mapped page.
                        ptr: unsafe { page.ptr.add(offset as usize) },
                        gpu_address: page.gpu_address + offset,
                    });
                }
                slot.page += 1;
                slot.cursor = 0;
            } else {
                let page = self.create_upload_page(UPLOAD_PAGE_SIZE)?;
                self.slots[self.slot].pages.push(page);
            }
        }
    }

    fn create_upload_page(&self, size: u64) -> Result<UploadPage> {
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: valid heap properties and description; the buffer is mapped
        // once and stays mapped for its lifetime, which upload heaps allow.
        unsafe {
            self.device
                .CreateCommittedResource(
                    &heap_properties(D3D12_HEAP_TYPE_UPLOAD),
                    D3D12_HEAP_FLAG_NONE,
                    &buffer_resource_desc(size, D3D12_RESOURCE_FLAG_NONE),
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                    None,
                    &mut resource,
                )
                .map_err(|e| self.removal_or(e, "allocating upload memory"))?;
            let resource = resource.expect("CreateCommittedResource succeeded");
            let mut ptr: *mut c_void = std::ptr::null_mut();
            resource.Map(0, None, Some(&mut ptr)).map_err(device_error("mapping upload memory"))?;
            let gpu_address = resource.GetGPUVirtualAddress();
            Ok(UploadPage { resource, ptr: ptr.cast(), size, gpu_address })
        }
    }

    // ---------------------------------------------------------------------
    // Textures
    // ---------------------------------------------------------------------

    /// Creates a texture. Its contents are undefined until written.
    pub fn create_texture(&mut self, desc: &TextureDesc) -> Result<Handle<Texture>> {
        let usage = desc.usage;
        let mut flags = D3D12_RESOURCE_FLAG_NONE;
        if usage.contains(TextureUsage::STORAGE) {
            flags |= D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        }
        if usage.contains(TextureUsage::RENDER_TARGET) {
            flags |= D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
        }
        if usage.contains(TextureUsage::DEPTH) {
            flags |= D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
        }
        let resource_desc = D3D12_RESOURCE_DESC {
            Dimension: match desc.kind {
                TextureKind::D3 { .. } => D3D12_RESOURCE_DIMENSION_TEXTURE3D,
                _ => D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            },
            Width: u64::from(desc.width),
            Height: desc.height,
            DepthOrArraySize: desc.depth_or_layers() as u16,
            MipLevels: desc.mips as u16,
            Format: desc.format.dxgi_resource(),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: flags,
            ..Default::default()
        };
        // Render and depth targets are always cleared to zero (depth is
        // reversed, so zero is "infinitely far"); telling Direct3D makes those
        // clears fast.
        let clear = D3D12_CLEAR_VALUE { Format: desc.format.dxgi(), ..Default::default() };
        let clear = usage
            .intersects(TextureUsage::RENDER_TARGET | TextureUsage::DEPTH)
            .then_some(&clear as *const _);

        // Textures that are only sampled, and uploaded in full before use,
        // can share heaps that are not zeroed (see memory.rs).
        let placeable = usage == TextureUsage::SAMPLED | TextureUsage::UPLOADED;
        if placeable && let Some((resource, placement)) = self.place_texture(resource_desc)? {
            let texture =
                self.register_texture(resource, desc.clone(), D3D12_RESOURCE_STATE_COMMON)?;
            self.textures.get_mut(texture).expect("just registered").placement = Some(placement);
            return Ok(texture);
        }

        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: valid descriptions that outlive the call.
        unsafe {
            self.device
                .CreateCommittedResource(
                    &heap_properties(D3D12_HEAP_TYPE_DEFAULT),
                    D3D12_HEAP_FLAG_NONE,
                    &resource_desc,
                    D3D12_RESOURCE_STATE_COMMON,
                    clear,
                    &mut resource,
                )
                .map_err(|e| self.removal_or(e, "creating a texture"))?;
        }
        let resource = resource.expect("CreateCommittedResource succeeded");
        self.register_texture(resource, desc.clone(), D3D12_RESOURCE_STATE_COMMON)
    }

    /// Places a sampled-only texture in the texture heaps: at 4 KiB alignment
    /// if it is small enough for that, else 64 KiB. `None` if it is too big
    /// to place, and is to be committed instead.
    fn place_texture(
        &mut self,
        mut desc: D3D12_RESOURCE_DESC,
    ) -> Result<Option<(ID3D12Resource, Placement)>> {
        desc.Alignment = u64::from(D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT);
        // SAFETY: plain query with a valid description.
        let mut info = unsafe { self.device.GetResourceAllocationInfo(0, &[desc]) };
        if info.Alignment != desc.Alignment {
            desc.Alignment = 0;
            // SAFETY: as above.
            info = unsafe { self.device.GetResourceAllocationInfo(0, &[desc]) };
        }
        if info.SizeInBytes == u64::MAX {
            return Ok(None);
        }
        let Some(placement) =
            self.texture_heaps.allocate(&self.device, info.SizeInBytes, info.Alignment)?
        else {
            return Ok(None);
        };
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: the range [offset, offset + size) of the heap was just
        // allocated for this resource alone, at the alignment it needs.
        let created = unsafe {
            self.device.CreatePlacedResource(
                self.texture_heaps.heap(placement),
                placement.offset,
                &desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut resource,
            )
        };
        if let Err(error) = created {
            self.texture_heaps.release(placement);
            return Err(self.removal_or(error, "placing a texture"));
        }
        Ok(Some((resource.expect("CreatePlacedResource succeeded"), placement)))
    }

    /// Bytes of video memory this process is using, by the operating
    /// system's count (every device in the process, and memory the driver
    /// and SDKs allocated themselves). `None` if the query fails.
    pub fn video_memory_in_use(&self) -> Option<u64> {
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: a plain query on a live adapter, written into `info`.
        unsafe { self.adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }
            .ok()
            .map(|()| info.CurrentUsage)
    }

    /// How much memory the heaps that sampled textures are placed in hold.
    pub fn memory_stats(&self) -> MemoryStats {
        let placed =
            self.textures.iter().filter(|(_, texture)| texture.placement.is_some()).count();
        self.texture_heaps.stats(placed)
    }

    /// Wraps an existing Direct3D texture (such as a swapchain buffer) in a
    /// handle and creates its views.
    pub(crate) fn register_texture(
        &mut self,
        resource: ID3D12Resource,
        desc: TextureDesc,
        state: D3D12_RESOURCE_STATES,
    ) -> Result<Handle<Texture>> {
        set_name(&resource, &desc.name);
        let usage = desc.usage;
        let layers = desc.depth_or_layers();
        let mut entry = Texture {
            resource,
            desc,
            state,
            srv: None,
            uavs: Vec::new(),
            rtv: None,
            dsv: None,
            placement: None,
        };
        let desc = &entry.desc;
        let resource = &entry.resource;

        if usage.contains(TextureUsage::SAMPLED) {
            let index = self.bindless.allocate()?;
            let (dimension, view) = match desc.kind {
                TextureKind::D2 => (
                    D3D12_SRV_DIMENSION_TEXTURE2D,
                    D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV { MipLevels: u32::MAX, ..Default::default() },
                    },
                ),
                TextureKind::Array { .. } => (
                    D3D12_SRV_DIMENSION_TEXTURE2DARRAY,
                    D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2DArray: D3D12_TEX2D_ARRAY_SRV {
                            MipLevels: u32::MAX,
                            ArraySize: layers,
                            ..Default::default()
                        },
                    },
                ),
                TextureKind::Cube => (
                    D3D12_SRV_DIMENSION_TEXTURECUBE,
                    D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        TextureCube: D3D12_TEXCUBE_SRV {
                            MipLevels: u32::MAX,
                            ..Default::default()
                        },
                    },
                ),
                TextureKind::D3 { .. } => (
                    D3D12_SRV_DIMENSION_TEXTURE3D,
                    D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture3D: D3D12_TEX3D_SRV { MipLevels: u32::MAX, ..Default::default() },
                    },
                ),
            };
            let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: desc.format.dxgi_srv(),
                ViewDimension: dimension,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: view,
            };
            // SAFETY: the resource is live, the view description matches it and
            // the destination slot was just allocated from the heap.
            unsafe {
                self.device.CreateShaderResourceView(
                    resource,
                    Some(&view),
                    self.bindless.cpu(index),
                );
            }
            entry.srv = Some(index);
        }

        if usage.contains(TextureUsage::STORAGE) {
            for mip in 0..desc.mips {
                let index = self.bindless.allocate()?;
                let (dimension, view) = match desc.kind {
                    TextureKind::D2 => (
                        D3D12_UAV_DIMENSION_TEXTURE2D,
                        D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                            Texture2D: D3D12_TEX2D_UAV { MipSlice: mip, PlaneSlice: 0 },
                        },
                    ),
                    TextureKind::Array { .. } | TextureKind::Cube => (
                        D3D12_UAV_DIMENSION_TEXTURE2DARRAY,
                        D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                            Texture2DArray: D3D12_TEX2D_ARRAY_UAV {
                                MipSlice: mip,
                                FirstArraySlice: 0,
                                ArraySize: layers,
                                PlaneSlice: 0,
                            },
                        },
                    ),
                    TextureKind::D3 { .. } => (
                        D3D12_UAV_DIMENSION_TEXTURE3D,
                        D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                            Texture3D: D3D12_TEX3D_UAV {
                                MipSlice: mip,
                                FirstWSlice: 0,
                                WSize: u32::MAX,
                            },
                        },
                    ),
                };
                let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: desc.format.dxgi_uav(),
                    ViewDimension: dimension,
                    Anonymous: view,
                };
                // SAFETY: as for the shader resource view above.
                unsafe {
                    self.device.CreateUnorderedAccessView(
                        resource,
                        None::<&ID3D12Resource>,
                        Some(&view),
                        self.bindless.cpu(index),
                    );
                }
                entry.uavs.push(index);
            }
        }

        if usage.contains(TextureUsage::RENDER_TARGET) {
            let index = self.rtvs.allocate()?;
            // SAFETY: the resource allows render targets; a null description
            // selects mip 0 in the resource's own format.
            unsafe { self.device.CreateRenderTargetView(resource, None, self.rtvs.cpu(index)) };
            entry.rtv = Some(index);
        }

        if usage.contains(TextureUsage::DEPTH) {
            let index = self.dsvs.allocate()?;
            let view = D3D12_DEPTH_STENCIL_VIEW_DESC {
                Format: desc.format.dxgi(),
                ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            // SAFETY: the resource allows depth-stencil use and the view format
            // is the depth format of its typeless resource format.
            unsafe {
                self.device.CreateDepthStencilView(resource, Some(&view), self.dsvs.cpu(index))
            };
            entry.dsv = Some(index);
        }

        Ok(self.textures.insert(entry))
    }

    /// Destroys a texture. The GPU memory is released once no submitted frame
    /// can still be using it. Destroying an already-destroyed handle is a no-op.
    pub fn destroy_texture(&mut self, texture: Handle<Texture>) {
        let Some(entry) = self.textures.remove(texture) else {
            return;
        };
        for index in entry.srv.into_iter().chain(entry.uavs) {
            self.defer(Garbage::Bindless(index));
        }
        if let Some(index) = entry.rtv {
            self.defer(Garbage::Rtv(index));
        }
        if let Some(index) = entry.dsv {
            self.defer(Garbage::Dsv(index));
        }
        self.defer(Garbage::Resource(entry.resource));
        if let Some(placement) = entry.placement {
            self.defer(Garbage::Placement(placement));
        }
    }

    pub(crate) fn texture(&self, texture: Handle<Texture>) -> &Texture {
        self.textures.get(texture).expect("texture handle is stale or was never valid")
    }

    /// The description a texture was created with.
    pub fn texture_desc(&self, texture: Handle<Texture>) -> &TextureDesc {
        &self.texture(texture).desc
    }

    /// Whether the handle refers to a live texture.
    pub fn texture_exists(&self, texture: Handle<Texture>) -> bool {
        self.textures.contains(texture)
    }

    /// The bindless index shaders use to read this texture
    /// (`ResourceDescriptorHeap[index]`).
    ///
    /// # Panics
    ///
    /// If the texture was not created with [`TextureUsage::SAMPLED`].
    pub fn texture_srv(&self, texture: Handle<Texture>) -> u32 {
        let entry = self.texture(texture);
        entry.srv.unwrap_or_else(|| panic!("texture '{}' is not SAMPLED", entry.desc.name))
    }

    /// The bindless index shaders use to write mip level `mip` of this texture.
    ///
    /// # Panics
    ///
    /// If the texture was not created with [`TextureUsage::STORAGE`] or has no
    /// such mip level.
    pub fn texture_uav(&self, texture: Handle<Texture>, mip: u32) -> u32 {
        let entry = self.texture(texture);
        *entry.uavs.get(mip as usize).unwrap_or_else(|| {
            panic!("texture '{}' has no STORAGE view for mip {mip}", entry.desc.name)
        })
    }

    /// Fills one mip level of one layer with pixel data.
    ///
    /// `data` is tightly packed rows (see [`Format::level_size`](crate::Format::level_size));
    /// for 3D textures it holds every slice of the mip level. The texture is
    /// left in the [`ResourceState::CopyDest`] state.
    pub fn upload_texture(
        &mut self,
        texture: Handle<Texture>,
        mip: u32,
        layer: u32,
        data: &[u8],
    ) -> Result<()> {
        let entry = self.texture(texture);
        let desc = &entry.desc;
        let (width, height) = desc.mip_size(mip);
        let depth = match desc.kind {
            TextureKind::D3 { depth } => (depth >> mip).max(1),
            _ => 1,
        };
        let (slice_bytes, row_bytes) = desc.format.level_size(width, height);
        let rows = desc.format.row_count(height) as usize;
        if data.len() != slice_bytes * depth as usize {
            return Err(Error::Config(format!(
                "texture '{}' mip {mip} needs {} bytes of data, got {}",
                desc.name,
                slice_bytes * depth as usize,
                data.len()
            )));
        }
        let subresource = mip + layer * desc.mips;
        let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut total = 0u64;
        // SAFETY: the out pointers refer to locals that outlive the call.
        unsafe {
            let resource_desc = entry.resource.GetDesc();
            self.device.GetCopyableFootprints(
                &resource_desc,
                subresource,
                1,
                0,
                Some(&mut footprint),
                None,
                None,
                Some(&mut total),
            );
        }
        let alloc = self.upload_alloc(total, D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT as u64)?;
        let pitch = footprint.Footprint.RowPitch as usize;
        // SAFETY: the allocation holds `total` bytes, which Direct3D computed
        // as `pitch * rows * depth` (minus trailing padding), and each source
        // row lies inside `data` (length checked above).
        unsafe {
            for slice in 0..depth as usize {
                for row in 0..rows {
                    let source = data.as_ptr().add(slice * slice_bytes + row * row_bytes);
                    let dest = alloc.ptr.add((slice * rows + row) * pitch);
                    std::ptr::copy_nonoverlapping(source, dest, row_bytes);
                }
            }
        }
        footprint.Offset = alloc.offset;
        self.transition_texture(texture, ResourceState::CopyDest);
        let entry = self.texture(texture);
        let dest = D3D12_TEXTURE_COPY_LOCATION {
            pResource: weak(&entry.resource),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: subresource },
        };
        let source = D3D12_TEXTURE_COPY_LOCATION {
            pResource: weak(&alloc.resource),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
        };
        // SAFETY: both resources are live for the frame; the footprint
        // describes memory inside the upload allocation.
        unsafe { self.list.CopyTextureRegion(&dest, 0, 0, 0, &source, None) };
        Ok(())
    }

    /// Reads back mip level 0 of a 2D texture as tightly packed rows.
    ///
    /// This submits the current frame and blocks until the GPU has finished,
    /// so it is meant for screenshots, tests and tools, not per-frame use.
    pub fn read_texture(&mut self, texture: Handle<Texture>) -> Result<Vec<u8>> {
        let entry = self.texture(texture);
        let (width, height) = (entry.desc.width, entry.desc.height);
        let format = entry.desc.format;
        let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut total = 0u64;
        // SAFETY: the out pointers refer to locals that outlive the call.
        unsafe {
            let resource_desc = entry.resource.GetDesc();
            self.device.GetCopyableFootprints(
                &resource_desc,
                0,
                1,
                0,
                Some(&mut footprint),
                None,
                None,
                Some(&mut total),
            );
        }
        let readback =
            self.create_buffer(&BufferDesc::raw("texture readback", total, BufferUsage::READBACK))?;
        let previous = self.texture(texture).state;
        self.transition_texture(texture, ResourceState::CopySource);
        let source = D3D12_TEXTURE_COPY_LOCATION {
            pResource: weak(&self.texture(texture).resource),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let dest = D3D12_TEXTURE_COPY_LOCATION {
            pResource: weak(&self.buffer(readback).resource),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
        };
        // SAFETY: both resources are live; the footprint fits the buffer.
        unsafe { self.list.CopyTextureRegion(&dest, 0, 0, 0, &source, None) };
        self.transition_texture_raw(texture, previous);
        self.flush()?;

        let (bytes, row_bytes) = format.level_size(width, height);
        let rows = format.row_count(height) as usize;
        let pitch = footprint.Footprint.RowPitch as usize;
        let mut pixels = vec![0u8; bytes];
        let mapped = self.map_readback(readback)?;
        for row in 0..rows {
            pixels[row * row_bytes..(row + 1) * row_bytes]
                .copy_from_slice(&mapped[row * pitch..row * pitch + row_bytes]);
        }
        self.destroy_buffer(readback);
        Ok(pixels)
    }

    // ---------------------------------------------------------------------
    // Buffers
    // ---------------------------------------------------------------------

    /// Creates a buffer. Its contents are zero until written.
    pub fn create_buffer(&mut self, desc: &BufferDesc) -> Result<Handle<Buffer>> {
        let usage = desc.usage;
        let size = desc.size.max(4).next_multiple_of(4);
        let readback = usage.contains(BufferUsage::READBACK);
        let acceleration = usage.contains(BufferUsage::ACCELERATION_STRUCTURE);
        let mut flags = D3D12_RESOURCE_FLAG_NONE;
        if usage.intersects(BufferUsage::STORAGE | BufferUsage::ACCELERATION_STRUCTURE) {
            flags |= D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        }
        let (heap, state) = if readback {
            (D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST)
        } else if acceleration {
            (D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE)
        } else {
            (D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON)
        };
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: valid descriptions that outlive the call.
        unsafe {
            self.device
                .CreateCommittedResource(
                    &heap_properties(heap),
                    D3D12_HEAP_FLAG_NONE,
                    &buffer_resource_desc(size, flags),
                    state,
                    None,
                    &mut resource,
                )
                .map_err(|e| self.removal_or(e, "creating a buffer"))?;
        }
        let resource = resource.expect("CreateCommittedResource succeeded");
        set_name(&resource, &desc.name);
        // SAFETY: plain query on a live buffer resource.
        let gpu_address = unsafe { resource.GetGPUVirtualAddress() };

        let (elements, stride, format, srv_flags, uav_flags) = if desc.stride > 0 {
            (
                (size / u64::from(desc.stride)) as u32,
                desc.stride,
                DXGI_FORMAT_UNKNOWN,
                D3D12_BUFFER_SRV_FLAG_NONE,
                D3D12_BUFFER_UAV_FLAG_NONE,
            )
        } else {
            (
                (size / 4) as u32,
                0,
                DXGI_FORMAT_R32_TYPELESS,
                D3D12_BUFFER_SRV_FLAG_RAW,
                D3D12_BUFFER_UAV_FLAG_RAW,
            )
        };

        let mut srv = None;
        if acceleration {
            let index = self.bindless.allocate()?;
            let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_UNKNOWN,
                ViewDimension: D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV {
                        Location: gpu_address,
                    },
                },
            };
            // SAFETY: acceleration-structure views take a null resource and
            // the structure's address; the slot was just allocated.
            unsafe {
                self.device.CreateShaderResourceView(
                    None::<&ID3D12Resource>,
                    Some(&view),
                    self.bindless.cpu(index),
                );
            }
            srv = Some(index);
        } else if usage.contains(BufferUsage::SHADER_READ) {
            let index = self.bindless.allocate()?;
            let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV {
                        FirstElement: 0,
                        NumElements: elements,
                        StructureByteStride: stride,
                        Flags: srv_flags,
                    },
                },
            };
            // SAFETY: the view covers exactly the buffer just created.
            unsafe {
                self.device.CreateShaderResourceView(
                    &resource,
                    Some(&view),
                    self.bindless.cpu(index),
                );
            }
            srv = Some(index);
        }

        let mut uav = None;
        if usage.contains(BufferUsage::STORAGE) {
            let index = self.bindless.allocate()?;
            let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV {
                        FirstElement: 0,
                        NumElements: elements,
                        StructureByteStride: stride,
                        CounterOffsetInBytes: 0,
                        Flags: uav_flags,
                    },
                },
            };
            // SAFETY: the view covers exactly the buffer just created.
            unsafe {
                self.device.CreateUnorderedAccessView(
                    &resource,
                    None::<&ID3D12Resource>,
                    Some(&view),
                    self.bindless.cpu(index),
                );
            }
            uav = Some(index);
        }

        let mut desc = desc.clone();
        desc.size = size;
        let entry = Buffer { resource, desc, state, srv, uav, gpu_address };
        Ok(self.buffers.insert(entry))
    }

    /// Creates a buffer and fills it with `data`.
    pub fn create_buffer_with_data(
        &mut self,
        desc: &BufferDesc,
        data: &[u8],
    ) -> Result<Handle<Buffer>> {
        let mut desc = desc.clone();
        desc.size = desc.size.max(data.len() as u64);
        let buffer = self.create_buffer(&desc)?;
        self.write_buffer(buffer, 0, data)?;
        Ok(buffer)
    }

    /// Destroys a buffer. See [`destroy_texture`](Device::destroy_texture).
    pub fn destroy_buffer(&mut self, buffer: Handle<Buffer>) {
        let Some(entry) = self.buffers.remove(buffer) else {
            return;
        };
        for index in entry.srv.into_iter().chain(entry.uav) {
            self.defer(Garbage::Bindless(index));
        }
        self.defer(Garbage::Resource(entry.resource));
    }

    pub(crate) fn buffer(&self, buffer: Handle<Buffer>) -> &Buffer {
        self.buffers.get(buffer).expect("buffer handle is stale or was never valid")
    }

    /// The description a buffer was created with (its size rounded up to a
    /// multiple of four bytes).
    pub fn buffer_desc(&self, buffer: Handle<Buffer>) -> &BufferDesc {
        &self.buffer(buffer).desc
    }

    /// The bindless index shaders use to read this buffer.
    ///
    /// # Panics
    ///
    /// If the buffer has neither [`BufferUsage::SHADER_READ`] nor
    /// [`BufferUsage::ACCELERATION_STRUCTURE`].
    pub fn buffer_srv(&self, buffer: Handle<Buffer>) -> u32 {
        let entry = self.buffer(buffer);
        entry.srv.unwrap_or_else(|| panic!("buffer '{}' is not SHADER_READ", entry.desc.name))
    }

    /// The bindless index shaders use to write this buffer.
    ///
    /// # Panics
    ///
    /// If the buffer was not created with [`BufferUsage::STORAGE`].
    pub fn buffer_uav(&self, buffer: Handle<Buffer>) -> u32 {
        let entry = self.buffer(buffer);
        entry.uav.unwrap_or_else(|| panic!("buffer '{}' is not STORAGE", entry.desc.name))
    }

    /// Copies `data` into a buffer at `offset`. The copy happens on the GPU
    /// timeline, in order with the other recorded commands. The buffer's
    /// state is preserved.
    pub fn write_buffer(&mut self, buffer: Handle<Buffer>, offset: u64, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let entry = self.buffer(buffer);
        if offset + data.len() as u64 > entry.desc.size {
            return Err(Error::Config(format!(
                "write of {} bytes at offset {offset} overruns buffer '{}' ({} bytes)",
                data.len(),
                entry.desc.name,
                entry.desc.size
            )));
        }
        let alloc = self.upload_alloc(data.len() as u64, 4)?;
        // SAFETY: the allocation holds at least `data.len()` bytes.
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), alloc.ptr, data.len()) };
        let previous = self.buffer(buffer).state;
        self.transition_buffer_raw(buffer, D3D12_RESOURCE_STATE_COPY_DEST);
        // SAFETY: both resources are live and the ranges were checked above.
        unsafe {
            self.list.CopyBufferRegion(
                &self.buffer(buffer).resource,
                offset,
                &alloc.resource,
                alloc.offset,
                data.len() as u64,
            );
        }
        self.transition_buffer_raw(buffer, previous);
        Ok(())
    }

    /// Reads back the whole contents of a buffer.
    ///
    /// Submits the current frame and blocks until the GPU has finished; meant
    /// for tests and tools.
    pub fn read_buffer(&mut self, buffer: Handle<Buffer>) -> Result<Vec<u8>> {
        let size = self.buffer(buffer).desc.size;
        let readback =
            self.create_buffer(&BufferDesc::raw("buffer readback", size, BufferUsage::READBACK))?;
        let previous = self.buffer(buffer).state;
        self.transition_buffer_raw(buffer, D3D12_RESOURCE_STATE_COPY_SOURCE);
        // SAFETY: both buffers are live and at least `size` bytes long.
        unsafe {
            self.list.CopyBufferRegion(
                &self.buffer(readback).resource,
                0,
                &self.buffer(buffer).resource,
                0,
                size,
            );
        }
        self.transition_buffer_raw(buffer, previous);
        self.flush()?;
        let bytes = self.map_readback(readback)?;
        self.destroy_buffer(readback);
        Ok(bytes)
    }

    /// Returns what a [`BufferUsage::READBACK`] buffer holds right now,
    /// without waiting for the GPU.
    ///
    /// Copies into the buffer recorded this frame have not run yet, and
    /// those from the last frame or two may not have either, so this is for
    /// values where being a few frames late does not matter (the exposure
    /// meter). Use [`read_buffer`](Device::read_buffer) when the result must
    /// be current.
    pub fn peek_buffer(&self, buffer: Handle<Buffer>) -> Result<Vec<u8>> {
        if !self.buffer(buffer).desc.usage.contains(BufferUsage::READBACK) {
            return Err(Error::Config("peek_buffer needs a READBACK buffer".into()));
        }
        self.map_readback(buffer)
    }

    /// Maps a readback buffer and returns its contents. The GPU must have
    /// finished writing it (call [`flush`](Device::flush) first).
    fn map_readback(&self, buffer: Handle<Buffer>) -> Result<Vec<u8>> {
        let entry = self.buffer(buffer);
        debug_assert!(entry.desc.usage.contains(BufferUsage::READBACK));
        let mut ptr: *mut c_void = std::ptr::null_mut();
        // SAFETY: readback buffers may be mapped for reading; the mapping
        // covers `desc.size` bytes and is copied out before unmapping.
        unsafe {
            entry
                .resource
                .Map(0, None, Some(&mut ptr))
                .map_err(device_error("mapping a readback buffer"))?;
            let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), entry.desc.size as usize);
            let copy = bytes.to_vec();
            entry.resource.Unmap(0, None);
            Ok(copy)
        }
    }

    // ---------------------------------------------------------------------
    // Raw access for the FSR integration
    // ---------------------------------------------------------------------

    /// The `ID3D12Device*`. For `tarn_fsr` only.
    #[doc(hidden)]
    pub fn raw_device(&self) -> *mut c_void {
        self.device.as_raw()
    }

    /// The `ID3D12CommandQueue*`. For `tarn_fsr` only.
    #[doc(hidden)]
    pub fn raw_queue(&self) -> *mut c_void {
        self.queue.as_raw()
    }

    /// The open `ID3D12GraphicsCommandList*`. For `tarn_fsr` only; call
    /// [`restore_state`](Device::restore_state) after recording into it.
    #[doc(hidden)]
    pub fn raw_command_list(&self) -> *mut c_void {
        self.list.as_raw()
    }

    /// The `IDXGIFactory*`. For `tarn_fsr` only.
    #[doc(hidden)]
    pub fn raw_dxgi_factory(&self) -> *mut c_void {
        self.dxgi.as_raw()
    }

    /// The `ID3D12Resource*` behind a texture. For `tarn_fsr` only.
    #[doc(hidden)]
    pub fn raw_texture(&self, texture: Handle<Texture>) -> *mut c_void {
        self.texture(texture).resource.as_raw()
    }

    /// The `DXGI_FORMAT` value of a texture's pixel format. For `tarn_fsr` only.
    #[doc(hidden)]
    pub fn raw_texture_format(&self, texture: Handle<Texture>) -> u32 {
        self.texture(texture).desc.format.dxgi().0 as u32
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // Let the GPU finish before the objects it is using are released.
        let _ = self.wait_for(self.last_signaled);
        // SAFETY: the event handle was created in `new` and is closed once.
        unsafe {
            let _ = CloseHandle(self.fence_event);
        }
        let errors = DEBUG_ERRORS.load(Ordering::Relaxed);
        if errors > 0 {
            warn!(errors, "the Direct3D debug layer reported errors during this run");
        }
    }
}

/// Picks the highest-performance hardware adapter.
fn pick_adapter(dxgi: &IDXGIFactory6) -> Result<(IDXGIAdapter4, DXGI_ADAPTER_DESC3)> {
    for index in 0.. {
        // SAFETY: plain enumeration; fails with DXGI_ERROR_NOT_FOUND past the end.
        let adapter: IDXGIAdapter4 = match unsafe {
            dxgi.EnumAdapterByGpuPreference(index, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE)
        } {
            Ok(adapter) => adapter,
            Err(_) => break,
        };
        // SAFETY: plain query on a live adapter.
        let desc = unsafe { adapter.GetDesc3() }.map_err(device_error("querying an adapter"))?;
        if desc.Flags.0 & DXGI_ADAPTER_FLAG3_SOFTWARE.0 == 0 {
            return Ok((adapter, desc));
        }
    }
    Err(Error::Unsupported("no hardware graphics adapter was found".into()))
}

/// Creates the device, preferring the Agility SDK runtime staged next to the
/// executable and falling back to the system runtime.
///
/// Returns the device, whether it uses the Agility runtime, and whether the
/// debug layer is active.
fn create_device(
    adapter: &IDXGIAdapter4,
    debug_layer: bool,
) -> Result<(ID3D12Device5, bool, bool)> {
    match create_device_agility(adapter, debug_layer) {
        Ok((device, debug_enabled)) => return Ok((device, true, debug_enabled)),
        Err(error) => warn!(
            "could not use the bundled Agility SDK runtime ({error}); falling back to the \
             system Direct3D 12 runtime. Run `cargo xtask stage` to copy it into place. \
             FSR frame generation needs it."
        ),
    }
    let mut device: Option<ID3D12Device5> = None;
    let mut debug_enabled = false;
    // SAFETY: the debug interface and device are created through the documented
    // entry points; the out pointers refer to locals.
    unsafe {
        if debug_layer {
            let mut debug: Option<ID3D12Debug> = None;
            match D3D12GetDebugInterface(&mut debug) {
                Ok(()) => {
                    debug.expect("debug interface").EnableDebugLayer();
                    debug_enabled = true;
                }
                Err(error) => warn_no_debug_layer(&error),
            }
        }
        D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_12_1, &mut device).map_err(|e| {
            Error::Unsupported(format!("this GPU does not support Direct3D 12.1: {e}"))
        })?;
    }
    Ok((device.expect("D3D12CreateDevice succeeded"), false, debug_enabled))
}

/// Explains why validation is off. On Windows the debug layer is only
/// available when the "Graphics Tools" optional feature is installed.
fn warn_no_debug_layer(error: &windows::core::Error) {
    warn!(
        "the Direct3D debug layer is unavailable ({error}); rendering continues without          validation. Install the Windows optional feature \"Graphics Tools\" to enable it."
    );
}

fn create_device_agility(
    adapter: &IDXGIAdapter4,
    debug_layer: bool,
) -> windows::core::Result<(ID3D12Device5, bool)> {
    let mut debug_enabled = false;
    const SDK_PATH: PCSTR = s!(".\\D3D12\\");
    // SAFETY: documented use of the independent-device factory. The path is a
    // static null-terminated string; out pointers refer to locals.
    unsafe {
        let mut config: Option<ID3D12SDKConfiguration1> = None;
        D3D12GetInterface(&CLSID_D3D12SDKConfiguration, &mut config)?;
        let config = config.expect("D3D12GetInterface succeeded");
        let factory: ID3D12DeviceFactory =
            config.CreateDeviceFactory(AGILITY_SDK_VERSION, SDK_PATH)?;
        if debug_layer {
            match factory.GetConfigurationInterface::<ID3D12Debug1>(&CLSID_D3D12Debug) {
                Ok(debug) => {
                    debug.EnableDebugLayer();
                    debug_enabled = true;
                }
                Err(error) => warn_no_debug_layer(&error),
            }
        }
        let mut device: Option<ID3D12Device5> = None;
        factory.CreateDevice(adapter, D3D_FEATURE_LEVEL_12_1, &mut device)?;
        Ok((device.expect("CreateDevice succeeded"), debug_enabled))
    }
}

/// Verifies the hardware floor. Returns whether mesh shaders are supported.
fn check_features(device: &ID3D12Device5, adapter: &str) -> Result<bool> {
    fn query<T>(device: &ID3D12Device5, feature: D3D12_FEATURE, data: &mut T) -> bool {
        // SAFETY: `data` is the structure Direct3D documents for `feature`
        // and the size passed is its exact size.
        unsafe {
            device
                .CheckFeatureSupport(feature, (data as *mut T).cast(), size_of::<T>() as u32)
                .is_ok()
        }
    }
    let unsupported = |what: &str| {
        Err(Error::Unsupported(format!("{adapter} does not support {what}, which Tarn requires")))
    };

    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    query(device, D3D12_FEATURE_D3D12_OPTIONS, &mut options);
    if options.ResourceBindingTier.0 < D3D12_RESOURCE_BINDING_TIER_3.0 {
        return unsupported("resource binding tier 3 (bindless)");
    }
    let mut options5 = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    query(device, D3D12_FEATURE_D3D12_OPTIONS5, &mut options5);
    if options5.RaytracingTier.0 < D3D12_RAYTRACING_TIER_1_1.0 {
        return unsupported("hardware ray tracing (DXR 1.1)");
    }
    let mut model = D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: D3D_SHADER_MODEL_6_6 };
    if !query(device, D3D12_FEATURE_SHADER_MODEL, &mut model)
        || model.HighestShaderModel.0 < D3D_SHADER_MODEL_6_6.0
    {
        return unsupported("shader model 6.6");
    }
    let mut options7 = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
    query(device, D3D12_FEATURE_D3D12_OPTIONS7, &mut options7);
    Ok(options7.MeshShaderTier.0 >= D3D12_MESH_SHADER_TIER_1.0)
}

/// Routes debug-layer messages into the log.
fn install_message_callback(device: &ID3D12Device5) {
    unsafe extern "system" fn callback(
        _category: D3D12_MESSAGE_CATEGORY,
        severity: D3D12_MESSAGE_SEVERITY,
        id: D3D12_MESSAGE_ID,
        description: PCSTR,
        _context: *mut c_void,
    ) {
        // Clearing to a color other than the one a target was created with
        // is legal and merely slower; not worth a warning every frame.
        if id == D3D12_MESSAGE_ID_CLEARRENDERTARGETVIEW_MISMATCHINGCLEARVALUE
            || id == D3D12_MESSAGE_ID_CLEARDEPTHSTENCILVIEW_MISMATCHINGCLEARVALUE
        {
            return;
        }
        // SAFETY: Direct3D passes a valid null-terminated string that lives
        // for the duration of the callback.
        let text = unsafe { description.to_string() }.unwrap_or_default();
        match severity {
            D3D12_MESSAGE_SEVERITY_CORRUPTION | D3D12_MESSAGE_SEVERITY_ERROR => {
                DEBUG_ERRORS.fetch_add(1, Ordering::Relaxed);
                error!(target: "d3d12", id = id.0, "{text}");
            }
            D3D12_MESSAGE_SEVERITY_WARNING => warn!(target: "d3d12", id = id.0, "{text}"),
            _ => debug!(target: "d3d12", id = id.0, "{text}"),
        }
    }

    let Ok(queue) = device.cast::<ID3D12InfoQueue1>() else {
        warn!("the debug layer is on but its message queue is unavailable");
        return;
    };
    let mut cookie = 0u32;
    // SAFETY: the callback is a static function that stays valid for the
    // process lifetime and uses no context pointer.
    let registered = unsafe {
        queue.RegisterMessageCallback(
            Some(callback),
            D3D12_MESSAGE_CALLBACK_FLAG_NONE,
            std::ptr::null_mut(),
            &mut cookie,
        )
    };
    if let Err(error) = registered {
        warn!("could not register the debug message callback: {error}");
    }
}
