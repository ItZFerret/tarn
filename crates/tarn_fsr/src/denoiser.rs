//! FSR Ray Regeneration: AMD's machine-learning denoiser for ray-traced
//! lighting.

use std::ffi::CStr;
use std::ptr;

use tarn_core::{Error, Handle, Result};
use tarn_rhi::{Device, Texture};
use tracing::warn;

use crate::loader::Api;
use crate::sys;
use crate::upscaler::{check, log_message, texture_resource};

/// One noisy signal and where its denoised version goes.
#[derive(Clone, Copy, Debug)]
pub struct DenoiseSignal {
    /// The noisy input, readable by compute shaders.
    pub input: Handle<Texture>,
    /// Where the denoised result goes. Must be writable from compute
    /// shaders and have the same format as `input`.
    pub output: Handle<Texture>,
}

/// One frame's inputs to the denoiser.
///
/// All textures are at render resolution. Radiance may be stored scaled
/// (pre-exposed), as long as the scale is the same for every signal.
#[derive(Clone, Copy, Debug)]
pub struct DenoiseFrame {
    /// Signed linear depth in the red channel: the view-space z coordinate of
    /// each pixel, negative in front of a right-handed camera.
    pub linear_depth: Handle<Texture>,
    /// Motion vectors: red and green are the screen motion, blue is the
    /// change in linear depth. Converted to what FSR expects with
    /// [`motion_scale`](Self::motion_scale).
    pub motion: Handle<Texture>,
    /// Red and green: octahedrally encoded world-space normal. Blue: linear
    /// roughness. Alpha: material type divided by 3 (0, 1/3, 2/3 or 1).
    pub normals: Handle<Texture>,
    /// The diffuse albedo the denoised diffuse light will be multiplied by,
    /// stored as its square root.
    pub diffuse_albedo: Handle<Texture>,
    /// The specular albedo (the specular lobe's directional albedo) the
    /// denoised specular light will be multiplied by, stored as its square
    /// root.
    pub specular_albedo: Handle<Texture>,
    /// Visibility of the dominant light. The input holds, in its red
    /// channel, the distance a shadow ray toward the light travelled before
    /// it hit something, or 65504 (the largest 16-bit float) if it hit
    /// nothing. The output receives the visibility from 0 to 1.
    pub visibility: DenoiseSignal,
    /// Indirect diffuse radiance, without the surface's albedo, with the
    /// ray's hit distance in alpha.
    pub diffuse: DenoiseSignal,
    /// Indirect specular radiance, without the surface's specular albedo,
    /// with the ray's hit distance in alpha.
    pub specular: DenoiseSignal,
    /// Direction the dominant light travels, from the light toward the scene.
    pub light_direction: [f32; 3],
    /// Color times intensity of the dominant light, scaled like the radiance.
    pub light_emission: [f32; 3],
    /// Angular radius of the dominant light in radians: the same cone the
    /// shadow rays were sampled in.
    pub light_angular_radius: f32,
    /// Factors that turn [`motion`](Self::motion) into "previous minus
    /// current texture coordinate" (x, y) and "previous minus current signed
    /// linear depth" (z).
    pub motion_scale: [f32; 3],
    /// The sub-pixel jitter this frame was rendered with, in pixels.
    pub jitter: [f32; 2],
    /// Camera position last frame minus camera position this frame.
    pub camera_delta: [f32; 3],
    /// World-to-view matrix, 16 floats in column-major order for column
    /// vectors (glam's `to_cols_array`).
    pub view: [f32; 16],
    /// View-to-clip matrix without jitter, in the same layout as `view`.
    pub projection: [f32; 16],
    /// Pixels whose absolute linear depth lies outside `[min, max]` (such as
    /// the sky) are passed through unchanged.
    pub depth_bounds: [f32; 2],
    /// Size of every input in pixels.
    pub render_size: [u32; 2],
    /// Frame counter. Must go up by one each frame; any other step makes
    /// the denoiser forget earlier frames.
    pub frame_index: u32,
    /// Set when the view changed abruptly (a camera cut, a resize), so
    /// earlier frames must not be reused.
    pub reset: bool,
}

/// An FSR Ray Regeneration context that denoises the visibility of one
/// dominant light (the sun), indirect diffuse and indirect specular light.
///
/// Requires an AMD Radeon RX 9000 series GPU (RDNA 4) or newer. Recreate it
/// when the render size grows past the size it was created for.
pub struct Denoiser {
    api: Api,
    context: sys::ffxContext,
    max_render_size: [u32; 2],
    provider: String,
}

/// The signals [`Denoiser`] denoises.
const SIGNALS: u32 = sys::FFX_DENOISER_SIGNAL_DOMINANT_LIGHT_VISIBILITY
    | sys::FFX_DENOISER_SIGNAL_INDIRECT_DIFFUSE
    | sys::FFX_DENOISER_SIGNAL_INDIRECT_SPECULAR;

impl Denoiser {
    /// Creates a denoiser for frames of up to `max_render_size` pixels.
    ///
    /// Returns [`Error::Unsupported`] when the FSR DLLs are missing or the
    /// GPU or driver does not support Ray Regeneration; the caller should
    /// then use another denoiser.
    pub fn new(device: &Device, max_render_size: [u32; 2]) -> Result<Self> {
        let api = Api::load()?;

        // Route the denoiser's messages to the log. Failing to do so only
        // loses messages, so the result is ignored.
        let debug = sys::ffxConfigureDescGlobalDebug {
            effectId: u64::from(sys::FFX_API_EFFECT_ID_DENOISER),
            fpMessage: Some(log_message),
            debugLevel: sys::FFX_API_CONFIGURE_GLOBALDEBUG_LEVEL_WARNINGS,
            ..Default::default()
        };
        // SAFETY: a null context configures global state; the descriptor is
        // live and of the type its header names, and the callback is a
        // function that lives for the whole process.
        unsafe { (api.configure)(ptr::null_mut(), &raw const debug.header) };

        let mut backend =
            sys::ffxCreateBackendDX12Desc { device: device.raw_device(), ..Default::default() };
        let mut create = sys::ffxCreateContextDescDenoiser {
            version: sys::FFX_DENOISER_VERSION,
            maxRenderSize: sys::FfxApiDimensions2D {
                width: max_render_size[0],
                height: max_render_size[1],
            },
            signalFlags: SIGNALS,
            checkerboardSignalFlags: sys::FFX_DENOISER_SIGNAL_NONE,
            flags: 0,
            ..Default::default()
        };
        create.header.pNext = &raw mut backend.header;

        let mut context: sys::ffxContext = ptr::null_mut();
        // SAFETY: the descriptor chain is two live, correctly typed
        // structures linked through `pNext`; the device pointer is a live
        // `ID3D12Device`; a null allocator selects the default one.
        let code =
            unsafe { (api.create_context)(&raw mut context, &raw mut create.header, ptr::null()) };
        check(code, "Ray Regeneration creation")?;
        if context.is_null() {
            return Err(Error::Unsupported("FSR returned no denoiser context".into()));
        }

        let mut denoiser = Self { api, context, max_render_size, provider: String::new() };
        denoiser.provider = denoiser.query_provider(device);
        Ok(denoiser)
    }

    /// The version of the context, or failing that (the denoiser provider
    /// does not answer that query), the newest version available.
    fn query_provider(&mut self, device: &Device) -> String {
        let mut query = sys::ffxQueryGetProviderVersion::default();
        // SAFETY: `query` is a live descriptor of the type its header names
        // and the context is live.
        let code = unsafe { (self.api.query)(&raw mut self.context, &raw mut query.header) };
        if code == sys::FFX_API_RETURN_OK && !query.versionName.is_null() {
            // SAFETY: the SDK returns a NUL-terminated string it owns for the
            // lifetime of the process.
            return unsafe { CStr::from_ptr(query.versionName) }.to_string_lossy().into_owned();
        }

        let mut count = 0u64;
        let mut versions = sys::ffxQueryDescGetVersions {
            createDescType: sys::FFX_API_CREATE_CONTEXT_DESC_TYPE_DENOISER,
            device: device.raw_device(),
            outputCount: &raw mut count,
            ..Default::default()
        };
        // SAFETY: a null context queries global state; the descriptor is live
        // and correctly typed, and its output pointer refers to a live local.
        let code = unsafe { (self.api.query)(ptr::null_mut(), &raw mut versions.header) };
        if code != sys::FFX_API_RETURN_OK || count == 0 {
            return "unknown version".to_owned();
        }
        let mut ids = vec![0u64; count as usize];
        let mut names = vec![ptr::null::<core::ffi::c_char>(); count as usize];
        versions.versionIds = ids.as_mut_ptr();
        versions.versionNames = names.as_mut_ptr();
        // SAFETY: as above; the two arrays hold `count` elements each, the
        // capacity `outputCount` announces.
        let code = unsafe { (self.api.query)(ptr::null_mut(), &raw mut versions.header) };
        match names.first() {
            Some(&name) if code == sys::FFX_API_RETURN_OK && count > 0 && !name.is_null() => {
                // SAFETY: the SDK returns NUL-terminated strings it owns for
                // the lifetime of the process.
                unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned()
            }
            _ => "unknown version".to_owned(),
        }
    }

    /// The name of the Ray Regeneration version in use, such as `1.2.1`.
    pub fn provider(&self) -> &str {
        &self.provider
    }

    /// The largest render size this context accepts.
    pub fn max_render_size(&self) -> [u32; 2] {
        self.max_render_size
    }

    /// Records the denoising of one frame into the device's open command
    /// list.
    ///
    /// The device's pipeline state is restored afterwards, so passes can
    /// carry on as if nothing happened.
    pub fn denoise(&mut self, device: &mut Device, frame: &DenoiseFrame) -> Result<()> {
        let signals = [frame.visibility, frame.diffuse, frame.specular];
        device.read_textures(&[
            frame.linear_depth,
            frame.motion,
            frame.normals,
            frame.diffuse_albedo,
            frame.specular_albedo,
        ]);
        device.read_textures(&signals.map(|signal| signal.input));
        device.write_textures(&signals.map(|signal| signal.output));

        let read = |texture| {
            texture_resource(device, texture, sys::FFX_API_RESOURCE_STATE_PIXEL_COMPUTE_READ, false)
        };
        let signal = |signal: DenoiseSignal| sys::FfxApiDenoiserSignal {
            input: read(signal.input),
            output: texture_resource(
                device,
                signal.output,
                sys::FFX_API_RESOURCE_STATE_UNORDERED_ACCESS,
                true,
            ),
            checkerboardOrigin: 0,
        };
        let matrix = |m: &[f32; 16]| {
            sys::ffxConvertToMatrix4x4(
                m,
                sys::FFX_API_MATRIX_COLUMN_MAJOR,
                sys::FFX_API_MATRIX_COLUMN_VECTORS,
            )
        };
        let coords3 = |[x, y, z]: [f32; 3]| sys::FfxApiFloatCoords3D { x, y, z };

        let mut specular = sys::ffxDispatchDescDenoiserIndirectSpecular {
            signal: signal(frame.specular),
            ..Default::default()
        };
        let mut diffuse = sys::ffxDispatchDescDenoiserIndirectDiffuse {
            signal: signal(frame.diffuse),
            ..Default::default()
        };
        diffuse.header.pNext = &raw mut specular.header;
        let mut light = sys::ffxDispatchDescDenoiserDominantLight {
            signal: signal(frame.visibility),
            direction: coords3(frame.light_direction),
            emission: coords3(frame.light_emission),
            angularRadius: frame.light_angular_radius,
            ..Default::default()
        };
        light.header.pNext = &raw mut diffuse.header;

        let mut flags = 0;
        if frame.reset {
            flags |= sys::FFX_DENOISER_DISPATCH_RESET;
        }
        let mut dispatch = sys::ffxDispatchDescDenoiser {
            commandList: device.raw_command_list(),
            linearDepth: read(frame.linear_depth),
            motionVectors: read(frame.motion),
            normals: read(frame.normals),
            specularAlbedo: read(frame.specular_albedo),
            diffuseAlbedo: read(frame.diffuse_albedo),
            motionVectorScale: coords3(frame.motion_scale),
            jitterOffsets: sys::FfxApiFloatCoords2D { x: frame.jitter[0], y: frame.jitter[1] },
            cameraPositionDelta: coords3(frame.camera_delta),
            view: matrix(&frame.view),
            projection: matrix(&frame.projection),
            linearDepthBounds: sys::FfxApiFloatBounds {
                min: frame.depth_bounds[0],
                max: frame.depth_bounds[1],
            },
            renderSize: sys::FfxApiDimensions2D {
                width: frame.render_size[0],
                height: frame.render_size[1],
            },
            frameIndex: frame.frame_index,
            flags,
            ..Default::default()
        };
        dispatch.header.pNext = &raw mut light.header;

        // SAFETY: the descriptor chain is four live, correctly typed
        // structures linked through `pNext`; every resource pointer refers to
        // a live texture in the state named beside it; the command list is
        // open.
        let code =
            unsafe { (self.api.dispatch)(&raw mut self.context, &raw const dispatch.header) };
        // FSR bound its own heaps, root signature and pipelines.
        device.restore_state();
        check(code, "Ray Regeneration")
    }
}

impl Drop for Denoiser {
    fn drop(&mut self) {
        if !self.context.is_null() {
            // SAFETY: the context was created by `ffxCreateContext` with the
            // default allocator and is destroyed exactly once. The caller
            // must have let the GPU finish the frames that used it, which
            // the renderer does by flushing before dropping.
            let code = unsafe { (self.api.destroy_context)(&raw mut self.context, ptr::null()) };
            if code != sys::FFX_API_RETURN_OK {
                warn!("FSR Ray Regeneration destruction failed (code {code})");
            }
        }
    }
}
