//! Lens effects: depth of field and motion blur.
//!
//! Both run at display resolution after upscaling (and after rain and snow,
//! which they blur too), on the exposed scene radiance, before bloom and tone
//! mapping. Settings: [`RenderSettings::depth_of_field`] and
//! [`RenderSettings::motion_blur`]. Shaders: `shaders/post/depth_of_field.hlsl`
//! and `shaders/post/motion_blur.hlsl`.

use bytemuck::{Pod, Zeroable};
use tarn_core::{Handle, Result};
use tarn_rhi::*;

use crate::pipelines::{PipelineId, Pipelines};
use crate::renderer::RenderSettings;

/// Longest motion blur, in display pixels.
const MAX_MOTION_PIXELS: f32 = 48.0;
/// Largest depth-of-field blur radius, in display pixels.
const MAX_COC_PIXELS: f32 = 24.0;

/// The textures a lens pass reads besides its input.
pub(crate) struct LensInputs {
    /// The depth buffer (render resolution).
    pub(crate) depth: Handle<Texture>,
    /// The G-buffer's motion vectors (render resolution).
    pub(crate) motion: Handle<Texture>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MotionBlurPass {
    input: u32,
    output: u32,
    depth: u32,
    motion: u32,
    shutter: f32,
    max_pixels: f32,
    _pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DepthOfFieldPass {
    input: u32,
    output: u32,
    depth: u32,
    _pad: u32,
    focus: f32,
    aperture: f32,
    focal_length: f32,
    max_pixels: f32,
}

/// The lens passes' pipelines and the display-sized texture they write to.
pub(crate) struct Lens {
    depth_of_field: PipelineId,
    motion_blur: PipelineId,
    scratch: Option<Handle<Texture>>,
}

impl Lens {
    pub(crate) fn new(device: &mut Device, pipelines: &mut Pipelines) -> Result<Self> {
        Ok(Self {
            depth_of_field: pipelines.compute(device, "post/depth_of_field.hlsl")?,
            motion_blur: pipelines.compute(device, "post/motion_blur.hlsl")?,
            scratch: None,
        })
    }

    /// A texture the size and format of `like`, kept between frames.
    fn scratch(&mut self, device: &mut Device, like: Handle<Texture>) -> Result<Handle<Texture>> {
        let (width, height) = {
            let desc = device.texture_desc(like);
            (desc.width, desc.height)
        };
        if let Some(texture) = self.scratch {
            let desc = device.texture_desc(texture);
            if (desc.width, desc.height) == (width, height) {
                return Ok(texture);
            }
            device.destroy_texture(texture);
        }
        let texture = device.create_texture(&TextureDesc::new_2d(
            "lens scratch",
            width,
            height,
            Format::Rgba16Float,
            TextureUsage::SAMPLED | TextureUsage::STORAGE,
        ))?;
        self.scratch = Some(texture);
        Ok(texture)
    }

    /// Applies whichever lens effects `settings` turn on to `color`, and
    /// returns the texture that holds the result (`color` itself, or the
    /// lens's own texture).
    pub(crate) fn apply(
        &mut self,
        device: &mut Device,
        pipelines: &Pipelines,
        settings: &RenderSettings,
        color: Handle<Texture>,
        inputs: &LensInputs,
    ) -> Result<Handle<Texture>> {
        let blur = settings.motion_blur.clamp(0.0, 1.0);
        if settings.depth_of_field.is_none() && blur <= 0.0 {
            return Ok(color);
        }
        let scratch = self.scratch(device, color)?;
        let desc = device.texture_desc(color);
        let (width, height) = (desc.width, desc.height);
        let mut current = color;
        let mut other = scratch;

        if let Some(lens) = settings.depth_of_field {
            let scope = device.begin_scope("Depth of field");
            device.read_textures(&[current, inputs.depth]);
            device.write_textures(&[other]);
            let focal_length = lens.focal_length.max(1.0) * 0.001;
            device.set_pass_constants(&DepthOfFieldPass {
                input: device.texture_srv(current),
                output: device.texture_uav(other, 0),
                depth: device.texture_srv(inputs.depth),
                _pad: 0,
                focus: lens.focus_distance,
                aperture: focal_length / lens.f_number.max(0.5),
                focal_length,
                max_pixels: MAX_COC_PIXELS,
            })?;
            device.dispatch_2d(pipelines.get(self.depth_of_field), width, height, 8);
            device.end_scope(scope);
            (current, other) = (other, current);
        }
        if blur > 0.0 {
            let scope = device.begin_scope("Motion blur");
            device.read_textures(&[current, inputs.depth, inputs.motion]);
            device.write_textures(&[other]);
            device.set_pass_constants(&MotionBlurPass {
                input: device.texture_srv(current),
                output: device.texture_uav(other, 0),
                depth: device.texture_srv(inputs.depth),
                motion: device.texture_srv(inputs.motion),
                shutter: blur,
                max_pixels: MAX_MOTION_PIXELS,
                _pad: [0.0; 2],
            })?;
            device.dispatch_2d(pipelines.get(self.motion_blur), width, height, 8);
            device.end_scope(scope);
            current = other;
        }
        Ok(current)
    }
}
