//! FSR Radiance Caching: AMD's neural radiance cache, a small network that
//! learns, while the game runs, how much light leaves each point of the scene
//! in each direction, so that paths can stop early and look the rest up.
//!
//! # How data reaches the SDK
//!
//! The SDK reads its inputs from, and writes its predictions to, structured
//! buffers. Tarn's shaders reach resources through the bindless heap that
//! `tarn_rhi` manages, and `tarn_rhi` does not hand out the Direct3D object
//! behind a buffer. So the shaders write their records into 32-bit textures
//! ("staging textures") laid out like the buffers would be, and
//! [`RadianceCache::dispatch`] copies them into buffers it owns, runs the SDK
//! on those, and copies the predictions back into a staging texture.
//!
//! A staging texture is an [`R32Uint`](tarn_rhi::Format::R32Uint) texture
//! [`STAGING_ROW_WORDS`] texels wide. Its texels, read row by row, are the
//! 32-bit words of the buffer: word `i` lives at texel
//! `(i % STAGING_ROW_WORDS, i / STAGING_ROW_WORDS)`. Since a row is a
//! multiple of 256 bytes, copying the texture into a buffer packs the rows
//! back to back with no padding.
//!
//! The records are the SDK's `CacheInput` ([`INPUT_WORDS`] words: position,
//! normal, view direction, albedo, roughness) and `CacheOutput`
//! ([`OUTPUT_WORDS`] words: RGB radiance). The counters texture holds two
//! words in its first row: the number of queries, then the number of
//! training samples.

use std::ffi::CStr;
use std::mem::ManuallyDrop;
use std::ptr;

use tarn_core::{Error, Handle, Result};
use tarn_rhi::{Device, Format, ResourceState, Texture};
use tracing::warn;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R32_UINT, DXGI_SAMPLE_DESC};
use windows::core::Interface;

use crate::loader::Api;
use crate::sys;
use crate::upscaler::{check, log_message};

/// 32-bit words in one cache input record (the SDK's `CacheInput`).
pub const INPUT_WORDS: u32 = 11;

/// 32-bit words in one cache output record (the SDK's `CacheOutput`).
pub const OUTPUT_WORDS: u32 = 3;

/// Width in texels of every staging texture but the counters'. 64 KiB per
/// row: a multiple of the 256-byte row alignment of texture copies, and
/// wide enough that a 4K frame's queries fit in the 16384 rows a texture
/// may have.
pub const STAGING_ROW_WORDS: u32 = 16384;

/// Width in texels of the counters staging texture.
pub const COUNTER_WORDS: u32 = 2;

/// Rows a staging texture needs to hold `records` records of `words` words.
pub fn staging_rows(records: u32, words: u32) -> u32 {
    (u64::from(records) * u64::from(words)).div_ceil(u64::from(STAGING_ROW_WORDS)).max(1) as u32
}

/// Copies of texture rows must be this many bytes apart (Direct3D's
/// `D3D12_TEXTURE_DATA_PITCH_ALIGNMENT`).
const ROW_PITCH_ALIGNMENT: u64 = 256;

/// One frame's staging textures and what to do with them. All textures
/// must be [`R32Uint`](tarn_rhi::Format::R32Uint) and laid out as the
/// [module documentation](self) describes.
#[derive(Clone, Copy, Debug)]
pub struct CacheFrame {
    /// Query records (`CacheInput`): the points whose outgoing radiance the
    /// renderer wants predicted. At least
    /// [`max_queries`](RadianceCache::max_queries) records.
    pub queries: Handle<Texture>,
    /// Receives one prediction (`CacheOutput`) per query, in the same order.
    /// Must be as large as `queries` needs to be for the same record count.
    pub predictions: Handle<Texture>,
    /// Training inputs (`CacheInput`). At least
    /// [`max_training`](RadianceCache::max_training) records.
    pub training_inputs: Handle<Texture>,
    /// Training targets (`CacheOutput`), one per training input: the
    /// radiance a path tracer measured leaving that point.
    pub training_targets: Handle<Texture>,
    /// [`COUNTER_WORDS`] texels: the number of queries, then the number of
    /// training samples. Neither may exceed the maximum the cache was
    /// created with.
    pub counters: Handle<Texture>,
    /// Whether to learn from this frame's training samples. Without it the
    /// cache only answers queries.
    pub train: bool,
    /// Forget everything learned so far, for example after a jump to a
    /// different place.
    pub reset: bool,
}

/// A buffer the SDK reads or writes, owned by the cache, and the state
/// Direct3D tracks it in.
struct SdkBuffer {
    resource: ID3D12Resource,
    /// Size in bytes.
    size: u64,
    /// Size of one element in bytes, for the SDK's structured views.
    stride: u32,
    state: D3D12_RESOURCE_STATES,
}

/// An FSR Radiance Caching context with the buffers it works on.
///
/// Requires a DirectX 12 GPU with shader model 6.6; AMD Radeon RX 9000
/// series GPUs (RDNA 4) use a faster backend built on matrix instructions
/// ([`uses_matrix_cores`](Self::uses_matrix_cores)).
pub struct RadianceCache {
    api: Api,
    context: sys::ffxContext,
    max_queries: u32,
    max_training: u32,
    wmma: bool,
    provider: String,
    queries: SdkBuffer,
    predictions: SdkBuffer,
    training_inputs: SdkBuffer,
    training_targets: SdkBuffer,
    counters: SdkBuffer,
}

impl RadianceCache {
    /// Creates a cache that answers up to `max_queries` queries and learns
    /// from up to `max_training` samples per frame. AMD suggests one query
    /// per pixel and training samples for 1 to 5% of the pixels.
    ///
    /// Returns [`Error::Unsupported`] when the FSR DLLs are missing or the
    /// GPU or driver does not support Radiance Caching; the caller should
    /// then render without the cache.
    pub fn new(device: &Device, max_queries: u32, max_training: u32) -> Result<Self> {
        let api = Api::load()?;
        let max_queries = max_queries.max(1);
        let max_training = max_training.max(1);

        // Route the cache's messages to the log. Failing to do so only
        // loses messages, so the result is ignored.
        let debug = sys::ffxConfigureDescGlobalDebug {
            effectId: u64::from(sys::FFX_API_EFFECT_ID_RADIANCECACHE),
            fpMessage: Some(log_message),
            debugLevel: sys::FFX_API_CONFIGURE_GLOBALDEBUG_LEVEL_WARNINGS,
            ..Default::default()
        };
        // SAFETY: a null context configures global state; the descriptor is
        // live and of the type its header names, and the callback is a
        // function that lives for the whole process.
        unsafe { (api.configure)(ptr::null_mut(), &raw const debug.header) };

        // The matrix-core (WMMA) backend first, as AMD's sample does; the
        // SDK refuses it with "invalid parameter" where it is unavailable.
        let (context, wmma) = match create_context(&api, device, max_queries, max_training, true) {
            Ok(context) => (context, true),
            Err(_) => (create_context(&api, device, max_queries, max_training, false)?, false),
        };

        // From here on, dropping `cache` destroys the context.
        let mut cache = Self {
            api,
            context,
            max_queries,
            max_training,
            wmma,
            provider: String::new(),
            queries: SdkBuffer::new(device, "radiance cache queries", max_queries, INPUT_WORDS)?,
            predictions: SdkBuffer::new(
                device,
                "radiance cache predictions",
                max_queries,
                OUTPUT_WORDS,
            )?,
            training_inputs: SdkBuffer::new(
                device,
                "radiance cache training inputs",
                max_training,
                INPUT_WORDS,
            )?,
            training_targets: SdkBuffer::new(
                device,
                "radiance cache training targets",
                max_training,
                OUTPUT_WORDS,
            )?,
            counters: SdkBuffer::counters(device)?,
        };
        cache.provider = cache.query_provider();
        Ok(cache)
    }

    /// The name of the Radiance Caching version in use, such as `0.9.0`.
    pub fn provider(&self) -> &str {
        &self.provider
    }

    /// Whether the cache runs on the matrix-core (WMMA) backend rather than
    /// the slower reference backend.
    pub fn uses_matrix_cores(&self) -> bool {
        self.wmma
    }

    /// The most queries one dispatch answers.
    pub fn max_queries(&self) -> u32 {
        self.max_queries
    }

    /// The most training samples one dispatch learns from.
    pub fn max_training(&self) -> u32 {
        self.max_training
    }

    /// The version of the context, or "unknown version" when the provider
    /// does not answer that query.
    fn query_provider(&mut self) -> String {
        let mut query = sys::ffxQueryGetProviderVersion::default();
        // SAFETY: `query` is a live descriptor of the type its header names
        // and the context is live.
        let code = unsafe { (self.api.query)(&raw mut self.context, &raw mut query.header) };
        if code == sys::FFX_API_RETURN_OK && !query.versionName.is_null() {
            // SAFETY: the SDK returns a NUL-terminated string it owns for the
            // lifetime of the process.
            return unsafe { CStr::from_ptr(query.versionName) }.to_string_lossy().into_owned();
        }
        "unknown version".to_owned()
    }

    /// Records one frame's work into the device's open command list: the
    /// staging textures are copied into the SDK's buffers, the cache
    /// predicts the outgoing radiance of every query and (if
    /// [`train`](CacheFrame::train) is set) learns from the training
    /// samples, and the predictions are copied into
    /// [`predictions`](CacheFrame::predictions).
    ///
    /// Leaves `predictions` in [`ResourceState::CopyDest`]; the device's
    /// pipeline state is restored afterwards, so passes can carry on as if
    /// nothing happened.
    pub fn dispatch(&mut self, device: &mut Device, frame: &CacheFrame) -> Result<()> {
        let (queries, training) = (self.max_queries, self.max_training);
        let staged = [
            (frame.queries, STAGING_ROW_WORDS, staging_rows(queries, INPUT_WORDS)),
            (frame.predictions, STAGING_ROW_WORDS, staging_rows(queries, OUTPUT_WORDS)),
            (frame.training_inputs, STAGING_ROW_WORDS, staging_rows(training, INPUT_WORDS)),
            (frame.training_targets, STAGING_ROW_WORDS, staging_rows(training, OUTPUT_WORDS)),
            (frame.counters, COUNTER_WORDS, 1),
        ];
        for (texture, width, height) in staged {
            let desc = device.texture_desc(texture);
            if desc.format != Format::R32Uint || desc.width != width || desc.height < height {
                return Err(Error::Config(format!(
                    "radiance cache staging texture '{}' is {}x{} {:?}; it must be {width} \
                     texels wide, at least {height} tall and R32Uint",
                    desc.name, desc.width, desc.height, desc.format
                )));
            }
        }

        let raw_list = device.raw_command_list();
        // SAFETY: `raw_list` is the device's live, open command list (an
        // `ID3D12GraphicsCommandList6`, which derives from the interface
        // borrowed here). The clone keeps it alive while the device is used.
        let list = unsafe { ID3D12GraphicsCommandList::from_raw_borrowed(&raw_list) }
            .ok_or_else(|| Error::Device("no open command list".into()))?
            .clone();

        // Staging textures -> SDK buffers.
        let mut inputs = [
            (frame.queries, &mut self.queries),
            (frame.training_inputs, &mut self.training_inputs),
            (frame.training_targets, &mut self.training_targets),
            (frame.counters, &mut self.counters),
        ];
        for (texture, _) in &inputs {
            device.transition_texture(*texture, ResourceState::CopySource);
        }
        let to_copy = D3D12_RESOURCE_STATE_COPY_DEST;
        submit_barriers(&list, inputs.iter_mut().filter_map(|(_, b)| b.transition(to_copy)));
        for (texture, buffer) in &inputs {
            copy_texture_to_buffer(device, &list, *texture, buffer)?;
        }
        let to_read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        submit_barriers(&list, inputs.iter_mut().filter_map(|(_, b)| b.transition(to_read)));
        let to_write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        submit_barriers(&list, self.predictions.transition(to_write));

        let mut flags = sys::FFX_RADIANCE_CACHE_DISPATCH_INFERENCE;
        if frame.train {
            flags |= sys::FFX_RADIANCE_CACHE_DISPATCH_TRAINING;
        }
        if frame.reset {
            flags |= sys::FFX_RADIANCE_CACHE_RESET;
        }
        let read = sys::FFX_API_RESOURCE_STATE_COMPUTE_READ;
        let dispatch = sys::ffxDispatchDescRadianceCache {
            commandList: device.raw_command_list(),
            predictionInputs: self.queries.describe(read),
            predictionOutputs: self
                .predictions
                .describe(sys::FFX_API_RESOURCE_STATE_UNORDERED_ACCESS),
            trainInputs: self.training_inputs.describe(read),
            trainTargets: self.training_targets.describe(read),
            sampleCounters: self.counters.describe(read),
            flags,
            ..Default::default()
        };
        // SAFETY: the descriptor is live and correctly typed; every resource
        // pointer refers to a live buffer owned by `self` in the state named
        // beside it; the command list is open.
        let code =
            unsafe { (self.api.dispatch)(&raw mut self.context, &raw const dispatch.header) };
        // FSR bound its own heaps, root signature and pipelines.
        device.restore_state();
        check(code, "Radiance Caching")?;

        // SDK predictions -> staging texture.
        submit_barriers(&list, self.predictions.transition(D3D12_RESOURCE_STATE_COPY_SOURCE));
        device.transition_texture(frame.predictions, ResourceState::CopyDest);
        copy_buffer_to_texture(device, &list, &self.predictions, frame.predictions)?;
        Ok(())
    }
}

impl Drop for RadianceCache {
    fn drop(&mut self) {
        if !self.context.is_null() {
            // SAFETY: the context was created by `ffxCreateContext` with the
            // default allocator and is destroyed exactly once. The caller
            // must have let the GPU finish the frames that used it, which
            // the renderer does by flushing before dropping.
            let code = unsafe { (self.api.destroy_context)(&raw mut self.context, ptr::null()) };
            if code != sys::FFX_API_RETURN_OK {
                warn!("FSR Radiance Caching destruction failed (code {code})");
            }
        }
    }
}

/// Creates a Radiance Caching context, on the matrix-core backend if `wmma`.
fn create_context(
    api: &Api,
    device: &Device,
    max_queries: u32,
    max_training: u32,
    wmma: bool,
) -> Result<sys::ffxContext> {
    let mut backend =
        sys::ffxCreateBackendDX12Desc { device: device.raw_device(), ..Default::default() };
    let mut create = sys::ffxCreateContextDescRadianceCache {
        flags: if wmma { sys::FFX_RADIANCE_CACHE_CONTEXT_TRY_FORCE_WMMA } else { 0 },
        version: sys::FFX_RADIANCECACHE_VERSION,
        maxInferenceSampleCount: max_queries,
        maxTrainingSampleCount: max_training,
        ..Default::default()
    };
    create.header.pNext = &raw mut backend.header;

    let mut context: sys::ffxContext = ptr::null_mut();
    // SAFETY: the descriptor chain is two live, correctly typed structures
    // linked through `pNext`; the device pointer is a live `ID3D12Device`; a
    // null allocator selects the default one.
    let code =
        unsafe { (api.create_context)(&raw mut context, &raw mut create.header, ptr::null()) };
    check(code, "Radiance Caching creation")?;
    if context.is_null() {
        return Err(Error::Unsupported("FSR returned no radiance cache context".into()));
    }
    Ok(context)
}

impl SdkBuffer {
    /// A buffer for `records` records of `words` 32-bit words, rounded up to
    /// whole staging rows so a staging texture can be copied into it whole.
    fn new(device: &Device, name: &str, records: u32, words: u32) -> Result<Self> {
        let size = u64::from(staging_rows(records, words)) * u64::from(STAGING_ROW_WORDS) * 4;
        Self::create(device, name, size, words * 4)
    }

    /// The two sample counters. One row of a texture copy takes up the full
    /// row alignment, even though only 8 bytes of it are used.
    fn counters(device: &Device) -> Result<Self> {
        Self::create(device, "radiance cache counters", ROW_PITCH_ALIGNMENT, 4)
    }

    fn create(device: &Device, name: &str, size: u64, stride: u32) -> Result<Self> {
        let raw_device = device.raw_device();
        // SAFETY: `raw_device` is the device's live `ID3D12Device`.
        let d3d = unsafe { ID3D12Device::from_raw_borrowed(&raw_device) }
            .ok_or_else(|| Error::Device("no Direct3D device".into()))?;
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: the descriptions are valid and outlive the call. Buffers
        // always start in the common state.
        unsafe {
            d3d.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut resource,
            )
        }
        .map_err(|e| Error::Device(format!("creating the {name} buffer: {e}")))?;
        let resource = resource.ok_or_else(|| Error::Device(format!("no {name} buffer")))?;
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the
        // call; Direct3D copies it. A missing debug name is harmless.
        let _ = unsafe { resource.SetName(windows::core::PCWSTR(wide.as_ptr())) };
        Ok(Self { resource, size, stride, state: D3D12_RESOURCE_STATE_COMMON })
    }

    /// The barrier that moves the buffer to `state`, if it is not there yet.
    fn transition(&mut self, state: D3D12_RESOURCE_STATES) -> Option<D3D12_RESOURCE_BARRIER> {
        if self.state == state {
            return None;
        }
        let barrier = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: ManuallyDrop::new(Some(self.resource.clone())),
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: self.state,
                    StateAfter: state,
                }),
            },
        };
        self.state = state;
        Some(barrier)
    }

    /// Describes the buffer to the SDK, which finds it in `state`.
    fn describe(&self, state: sys::FfxApiResourceState) -> sys::FfxApiResource {
        let mut resource = sys::ffxApiGetResourceDX12(
            self.resource.as_raw(),
            &sys::ResourceDescDX12 {
                dimension: 1, // D3D12_RESOURCE_DIMENSION_BUFFER
                format: 0,    // DXGI_FORMAT_UNKNOWN
                width: self.size,
                height: 1,
                depth_or_array_size: 1,
                mip_levels: 1,
                flags: 0x4, // ALLOW_UNORDERED_ACCESS
            },
            state,
            0,
        );
        // The header's helper reports a stride of 1; the SDK reads it to
        // build structured views, as AMD's sample notes.
        resource.description.height = self.stride;
        resource
    }
}

/// Records `barriers` and releases the references they hold.
fn submit_barriers(
    list: &ID3D12GraphicsCommandList,
    barriers: impl IntoIterator<Item = D3D12_RESOURCE_BARRIER>,
) {
    let barriers: Vec<_> = barriers.into_iter().collect();
    if barriers.is_empty() {
        return;
    }
    // SAFETY: every barrier refers to a live buffer and the state Direct3D
    // tracks it in; the command list is open.
    unsafe { list.ResourceBarrier(&barriers) };
    for barrier in barriers {
        // SAFETY: every barrier built by `SdkBuffer::transition` is a
        // transition barrier, so `Transition` is the active field.
        let transition = ManuallyDrop::into_inner(unsafe { barrier.Anonymous.Transition });
        drop(ManuallyDrop::into_inner(transition.pResource));
    }
}

/// The layout of a staging texture's rows inside a buffer: back to back.
fn footprint(device: &Device, texture: Handle<Texture>) -> D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
    let desc = device.texture_desc(texture);
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
        Offset: 0,
        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
            Format: DXGI_FORMAT_R32_UINT,
            Width: desc.width,
            Height: desc.height,
            Depth: 1,
            RowPitch: (u64::from(desc.width) * 4).next_multiple_of(ROW_PITCH_ALIGNMENT) as u32,
        },
    }
}

/// Copies as many whole rows of `texture` as fit into `buffer`.
fn copy_texture_to_buffer(
    device: &Device,
    list: &ID3D12GraphicsCommandList,
    texture: Handle<Texture>,
    buffer: &SdkBuffer,
) -> Result<()> {
    let mut placed = footprint(device, texture);
    let pitch = u64::from(placed.Footprint.RowPitch);
    placed.Footprint.Height = placed.Footprint.Height.min((buffer.size / pitch).max(1) as u32);
    let source_box = D3D12_BOX {
        left: 0,
        top: 0,
        front: 0,
        right: placed.Footprint.Width,
        bottom: placed.Footprint.Height,
        back: 1,
    };
    copy_region(device, list, texture, buffer, placed, CopyDirection::TextureToBuffer(source_box))
}

/// Copies as much of `buffer` as `texture` holds into it.
fn copy_buffer_to_texture(
    device: &Device,
    list: &ID3D12GraphicsCommandList,
    buffer: &SdkBuffer,
    texture: Handle<Texture>,
) -> Result<()> {
    let mut placed = footprint(device, texture);
    let pitch = u64::from(placed.Footprint.RowPitch);
    placed.Footprint.Height = placed.Footprint.Height.min((buffer.size / pitch).max(1) as u32);
    copy_region(device, list, texture, buffer, placed, CopyDirection::BufferToTexture)
}

/// Which way [`copy_region`] copies.
enum CopyDirection {
    /// From the texture, limited to the box, into the buffer.
    TextureToBuffer(D3D12_BOX),
    /// From the buffer into the top-left corner of the texture.
    BufferToTexture,
}

/// Records a copy between a staging texture (subresource 0) and a buffer
/// laid out as `placed` describes.
fn copy_region(
    device: &Device,
    list: &ID3D12GraphicsCommandList,
    texture: Handle<Texture>,
    buffer: &SdkBuffer,
    placed: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    direction: CopyDirection,
) -> Result<()> {
    let raw_texture = device.raw_texture(texture);
    // SAFETY: `raw_texture` is the live `ID3D12Resource` of a texture the
    // device owns.
    let texture_resource = unsafe { ID3D12Resource::from_raw_borrowed(&raw_texture) }
        .ok_or_else(|| Error::Device("staging texture has no resource".into()))?
        .clone();
    let texture_location = D3D12_TEXTURE_COPY_LOCATION {
        pResource: ManuallyDrop::new(Some(texture_resource)),
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    let buffer_location = D3D12_TEXTURE_COPY_LOCATION {
        pResource: ManuallyDrop::new(Some(buffer.resource.clone())),
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: placed },
    };
    match direction {
        // SAFETY: both resources are live and in the copy states the
        // callers set; the footprint fits inside the buffer and the box
        // inside the texture.
        CopyDirection::TextureToBuffer(source_box) => unsafe {
            list.CopyTextureRegion(
                &buffer_location,
                0,
                0,
                0,
                &texture_location,
                Some(&raw const source_box),
            );
        },
        // SAFETY: as above; the footprint's rows fit inside the texture.
        CopyDirection::BufferToTexture => unsafe {
            list.CopyTextureRegion(&texture_location, 0, 0, 0, &buffer_location, None);
        },
    }
    drop(ManuallyDrop::into_inner(texture_location.pResource));
    drop(ManuallyDrop::into_inner(buffer_location.pResource));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_rows_round_up() {
        assert_eq!(staging_rows(0, INPUT_WORDS), 1);
        assert_eq!(staging_rows(1, INPUT_WORDS), 1);
        assert_eq!(staging_rows(STAGING_ROW_WORDS, OUTPUT_WORDS), OUTPUT_WORDS);
        assert_eq!(staging_rows(STAGING_ROW_WORDS + 1, OUTPUT_WORDS), OUTPUT_WORDS + 1);
        // A 4K frame's queries fit in a texture.
        assert!(staging_rows(3840 * 2160, INPUT_WORDS) <= 16384);
    }

    #[test]
    fn staging_rows_are_aligned_for_copies() {
        assert_eq!(u64::from(STAGING_ROW_WORDS) * 4 % ROW_PITCH_ALIGNMENT, 0);
    }
}
