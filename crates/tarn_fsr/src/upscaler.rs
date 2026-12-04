//! FSR upscaling: rendering at a lower resolution and reconstructing the
//! display-resolution image from several frames.

use std::ffi::CStr;
use std::ptr;

use tarn_core::{Error, Handle, Result};
use tarn_rhi::{Device, Texture};
use tracing::{debug, warn};

use crate::loader::Api;
use crate::sys;

/// How much lower than the display resolution the scene is rendered.
///
/// Even [`NativeAa`](Quality::NativeAa), which renders at full resolution,
/// is worth using: FSR then acts as high-quality anti-aliasing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Quality {
    /// Render at display resolution; FSR only anti-aliases.
    NativeAa,
    /// Render at 67% of the display resolution per axis.
    #[default]
    Quality,
    /// Render at 59% per axis.
    Balanced,
    /// Render at 50% per axis.
    Performance,
    /// Render at 33% per axis.
    UltraPerformance,
}

impl Quality {
    /// Display size divided by render size, per axis.
    pub fn ratio(self) -> f32 {
        match self {
            Quality::NativeAa => 1.0,
            Quality::Quality => 1.5,
            Quality::Balanced => 1.7,
            Quality::Performance => 2.0,
            Quality::UltraPerformance => 3.0,
        }
    }

    /// The resolution to render at for a display of `width` x `height`.
    pub fn render_size(self, width: u32, height: u32) -> (u32, u32) {
        let scale = |size: u32| ((size as f32 / self.ratio()).round() as u32).max(1);
        (scale(width), scale(height))
    }

    /// The texture level-of-detail bias that keeps textures as sharp as
    /// they would be at display resolution (AMD's recommendation).
    pub fn mip_bias(self) -> f32 {
        -self.ratio().log2() - 1.0
    }

    /// Parses a quality name as used in settings: `native`, `quality`,
    /// `balanced`, `performance` or `ultra`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "native" => Some(Quality::NativeAa),
            "quality" => Some(Quality::Quality),
            "balanced" => Some(Quality::Balanced),
            "performance" => Some(Quality::Performance),
            "ultra" => Some(Quality::UltraPerformance),
            _ => None,
        }
    }
}

/// One frame's inputs to the upscaler.
#[derive(Clone, Copy, Debug)]
pub struct UpscaleFrame {
    /// The lit frame in linear HDR, at render resolution.
    pub color: Handle<Texture>,
    /// Its depth buffer (reversed, infinite far plane).
    pub depth: Handle<Texture>,
    /// Motion vectors: previous minus current texture coordinate, without
    /// jitter, in the first two channels.
    pub motion: Handle<Texture>,
    /// Where the display-resolution result goes. Must be writable from
    /// compute shaders.
    pub output: Handle<Texture>,
    /// Size of the three inputs in pixels.
    pub render_size: [u32; 2],
    /// The sub-pixel jitter this frame was rendered with, as returned by
    /// [`Upscaler::jitter`].
    pub jitter: [f32; 2],
    /// Seconds since the previous frame.
    pub delta_time: f32,
    /// What the color was multiplied by before it was stored (1 if nothing).
    pub pre_exposure: f32,
    /// Distance to the camera's near plane.
    pub near: f32,
    /// The camera's vertical field of view in radians.
    pub fov_y: f32,
    /// Set when the view changed abruptly (a camera cut, a resize), so
    /// earlier frames must not be reused.
    pub reset: bool,
    /// Extra sharpening from 0 (none) to 1.
    pub sharpness: f32,
}

/// Receives messages from the FSR runtime and forwards them to the log.
pub(crate) unsafe extern "C" fn log_message(kind: u32, message: *const u16) {
    if message.is_null() {
        return;
    }
    // SAFETY: the SDK passes a NUL-terminated wide string that is valid for
    // the duration of the call.
    let text = unsafe {
        let mut length = 0;
        while *message.add(length) != 0 {
            length += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(message, length))
    };
    if kind == sys::FFX_API_MESSAGE_TYPE_ERROR {
        warn!("FSR: {text}");
    } else {
        debug!("FSR: {text}");
    }
}

pub(crate) fn check(code: sys::ffxReturnCode_t, what: &str) -> Result<()> {
    if code == sys::FFX_API_RETURN_OK {
        return Ok(());
    }
    let reason = match code {
        sys::FFX_API_RETURN_ERROR_UNKNOWN_DESCTYPE => "unknown descriptor type",
        sys::FFX_API_RETURN_ERROR_RUNTIME_ERROR => "runtime error",
        sys::FFX_API_RETURN_NO_PROVIDER => "no provider for this effect on this GPU and driver",
        sys::FFX_API_RETURN_ERROR_MEMORY => "out of memory",
        sys::FFX_API_RETURN_ERROR_PARAMETER => "invalid parameter",
        sys::FFX_API_RETURN_PROVIDER_NO_SUPPORT_NEW_DESCTYPE => {
            "the provider is older than this descriptor"
        }
        _ => "error",
    };
    Err(Error::Unsupported(format!("FSR {what} failed: {reason} (code {code})")))
}

/// Describes a texture to FSR. `state` is the state the texture is in when
/// FSR uses it; `writable` says FSR may write to it from compute shaders.
pub(crate) fn texture_resource(
    device: &Device,
    texture: Handle<Texture>,
    state: sys::FfxApiResourceState,
    writable: bool,
) -> sys::FfxApiResource {
    let desc = device.texture_desc(texture);
    sys::ffxApiGetResourceDX12(
        device.raw_texture(texture),
        &sys::ResourceDescDX12 {
            dimension: 3, // D3D12_RESOURCE_DIMENSION_TEXTURE2D
            format: device.raw_texture_format(texture),
            width: u64::from(desc.width),
            height: desc.height,
            depth_or_array_size: 1,
            mip_levels: desc.mips as u16,
            flags: if writable { 0x4 } else { 0 }, // ALLOW_UNORDERED_ACCESS
        },
        state,
        0,
    )
}

/// An FSR upscaling context for one display size.
///
/// Create one, render each frame with the projection offset by
/// [`jitter`](Upscaler::jitter), then call [`upscale`](Upscaler::upscale).
/// Recreate it when the display size or the maximum render size changes.
pub struct Upscaler {
    api: Api,
    context: sys::ffxContext,
    display_size: [u32; 2],
    provider: String,
}

impl Upscaler {
    /// Creates an upscaling context that renders at up to `max_render_size`
    /// and outputs `display_size`.
    ///
    /// Returns [`Error::Unsupported`] when the FSR DLLs are missing or
    /// refuse this GPU; the caller should then render without upscaling.
    pub fn new(device: &Device, max_render_size: [u32; 2], display_size: [u32; 2]) -> Result<Self> {
        let api = Api::load()?;
        let mut backend =
            sys::ffxCreateBackendDX12Desc { device: device.raw_device(), ..Default::default() };
        let mut version = sys::ffxCreateContextDescUpscaleVersion {
            version: sys::FFX_UPSCALER_VERSION,
            ..Default::default()
        };
        version.header.pNext = &raw mut backend.header;
        let mut create = sys::ffxCreateContextDescUpscale {
            flags: sys::FFX_UPSCALE_ENABLE_HIGH_DYNAMIC_RANGE
                | sys::FFX_UPSCALE_ENABLE_DEPTH_INVERTED
                | sys::FFX_UPSCALE_ENABLE_DEPTH_INFINITE
                | sys::FFX_UPSCALE_ENABLE_AUTO_EXPOSURE,
            maxRenderSize: sys::FfxApiDimensions2D {
                width: max_render_size[0],
                height: max_render_size[1],
            },
            maxUpscaleSize: sys::FfxApiDimensions2D {
                width: display_size[0],
                height: display_size[1],
            },
            fpMessage: Some(log_message),
            ..Default::default()
        };
        create.header.pNext = &raw mut version.header;

        let mut context: sys::ffxContext = ptr::null_mut();
        // SAFETY: the descriptor chain is three live, correctly typed
        // structures linked through `pNext`; the device pointer is a live
        // `ID3D12Device`; a null allocator selects the default one.
        let code =
            unsafe { (api.create_context)(&raw mut context, &raw mut create.header, ptr::null()) };
        check(code, "upscaler creation")?;
        if context.is_null() {
            return Err(Error::Unsupported("FSR returned no upscaler context".into()));
        }

        let mut upscaler = Self { api, context, display_size, provider: String::new() };
        upscaler.provider = upscaler.query_provider();
        Ok(upscaler)
    }

    fn query_provider(&mut self) -> String {
        let mut query = sys::ffxQueryGetProviderVersion::default();
        // SAFETY: `query` is a live descriptor of the type its header names
        // and the context is live.
        let code = unsafe { (self.api.query)(&raw mut self.context, &raw mut query.header) };
        if code != sys::FFX_API_RETURN_OK || query.versionName.is_null() {
            return "unknown version".to_owned();
        }
        // SAFETY: the SDK returns a NUL-terminated string it owns for the
        // lifetime of the process.
        unsafe { CStr::from_ptr(query.versionName) }.to_string_lossy().into_owned()
    }

    /// The name of the FSR version in use, such as `4.1.2`. The newest one
    /// the GPU and driver support is chosen automatically.
    pub fn provider(&self) -> &str {
        &self.provider
    }

    /// The display size this context was created for.
    pub fn display_size(&self) -> [u32; 2] {
        self.display_size
    }

    /// The sub-pixel offset, in pixels, to render frame number `frame` with
    /// when rendering `render_width` pixels wide.
    ///
    /// Shift the projection by `(2 x / render_width, -2 y / render_height)`
    /// in clip space, and pass the same offset back in
    /// [`UpscaleFrame::jitter`].
    pub fn jitter(&mut self, frame: u32, render_width: u32) -> [f32; 2] {
        let mut phase_count = 0i32;
        let mut count_query = sys::ffxQueryDescUpscaleGetJitterPhaseCount {
            renderWidth: render_width,
            displayWidth: self.display_size[0],
            pOutPhaseCount: &raw mut phase_count,
            ..Default::default()
        };
        // SAFETY: the descriptor is live and correctly typed, and its output
        // pointer refers to a live local.
        let code = unsafe { (self.api.query)(&raw mut self.context, &raw mut count_query.header) };
        if code != sys::FFX_API_RETURN_OK || phase_count <= 0 {
            return [0.0; 2];
        }
        let mut offset = [0.0f32; 2];
        let [x, y] = &mut offset;
        let mut offset_query = sys::ffxQueryDescUpscaleGetJitterOffset {
            index: (frame % phase_count as u32) as i32,
            phaseCount: phase_count,
            pOutX: x,
            pOutY: y,
            ..Default::default()
        };
        // SAFETY: as above; both output pointers refer to live locals.
        let code = unsafe { (self.api.query)(&raw mut self.context, &raw mut offset_query.header) };
        if code == sys::FFX_API_RETURN_OK { offset } else { [0.0; 2] }
    }

    /// Records the upscale of one frame into the device's open command list.
    ///
    /// The device's pipeline state is restored afterwards, so passes can
    /// carry on as if nothing happened.
    pub fn upscale(&mut self, device: &mut Device, frame: &UpscaleFrame) -> Result<()> {
        device.read_textures(&[frame.color, frame.depth, frame.motion]);
        device.write_textures(&[frame.output]);
        let resource =
            |texture, state, writable| texture_resource(device, texture, state, writable);
        let read = sys::FFX_API_RESOURCE_STATE_PIXEL_COMPUTE_READ;
        let [render_width, render_height] = frame.render_size;
        let dispatch = sys::ffxDispatchDescUpscale {
            commandList: device.raw_command_list(),
            color: resource(frame.color, read, false),
            depth: resource(frame.depth, read, false),
            motionVectors: resource(frame.motion, read, false),
            output: resource(frame.output, sys::FFX_API_RESOURCE_STATE_UNORDERED_ACCESS, true),
            jitterOffset: sys::FfxApiFloatCoords2D { x: frame.jitter[0], y: frame.jitter[1] },
            // Motion vectors are in texture coordinates; FSR wants pixels.
            motionVectorScale: sys::FfxApiFloatCoords2D {
                x: render_width as f32,
                y: render_height as f32,
            },
            renderSize: sys::FfxApiDimensions2D { width: render_width, height: render_height },
            upscaleSize: sys::FfxApiDimensions2D {
                width: self.display_size[0],
                height: self.display_size[1],
            },
            enableSharpening: frame.sharpness > 0.0,
            sharpness: frame.sharpness.clamp(0.0, 1.0),
            frameTimeDelta: (frame.delta_time * 1000.0).max(0.01),
            preExposure: frame.pre_exposure.max(1e-6),
            reset: frame.reset,
            // With a reversed, infinite depth buffer only the finite plane
            // matters; the other stands for "infinitely far".
            cameraNear: frame.near,
            cameraFar: f32::MAX,
            cameraFovAngleVertical: frame.fov_y,
            viewSpaceToMetersFactor: 1.0,
            ..Default::default()
        };
        // SAFETY: the descriptor is live and correctly typed; every resource
        // pointer refers to a live texture in the state named beside it; the
        // command list is open.
        let code =
            unsafe { (self.api.dispatch)(&raw mut self.context, &raw const dispatch.header) };
        // FSR bound its own heaps, root signature and pipelines.
        device.restore_state();
        check(code, "upscale")
    }
}

impl Drop for Upscaler {
    fn drop(&mut self) {
        if !self.context.is_null() {
            // SAFETY: the context was created by `ffxCreateContext` with the
            // default allocator and is destroyed exactly once. The caller
            // must have let the GPU finish the frames that used it, which
            // the renderer does by flushing before dropping.
            let code = unsafe { (self.api.destroy_context)(&raw mut self.context, ptr::null()) };
            if code != sys::FFX_API_RETURN_OK {
                warn!("FSR upscaler destruction failed (code {code})");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_sizes_follow_the_ratios() {
        assert_eq!(Quality::NativeAa.render_size(1920, 1080), (1920, 1080));
        assert_eq!(Quality::Quality.render_size(1920, 1080), (1280, 720));
        assert_eq!(Quality::Performance.render_size(3840, 2160), (1920, 1080));
        assert_eq!(Quality::UltraPerformance.render_size(3840, 2160), (1280, 720));
        assert_eq!(Quality::Performance.render_size(1, 1), (1, 1));
    }

    #[test]
    fn mip_bias_grows_with_the_upscaling_ratio() {
        assert_eq!(Quality::NativeAa.mip_bias(), -1.0);
        assert_eq!(Quality::Performance.mip_bias(), -2.0);
        assert!(Quality::UltraPerformance.mip_bias() < Quality::Performance.mip_bias());
    }

    #[test]
    fn quality_names_round_trip() {
        assert_eq!(Quality::from_name("balanced"), Some(Quality::Balanced));
        assert_eq!(Quality::from_name("nonsense"), None);
    }
}
