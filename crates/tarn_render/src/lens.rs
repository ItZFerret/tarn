//! Lens effects: depth of field and motion blur.
//!
//! Both run at display resolution after upscaling (and after rain and snow,
//! which they blur too), on the exposed scene radiance, before bloom and tone
//! mapping, as passes of the frame's render graph. Settings: [`RenderSettings::depth_of_field`] and
//! [`RenderSettings::motion_blur`]. Shaders: `shaders/post/depth_of_field.hlsl`
//! and `shaders/post/motion_blur.hlsl`.

use bytemuck::{Pod, Zeroable};
use tarn_core::Result;
use tarn_graph::{RenderGraph, TextureId};
use tarn_rhi::*;

use crate::pipelines::{PipelineId, Pipelines};
use crate::renderer::RenderSettings;

/// Longest motion blur, in display pixels.
const MAX_MOTION_PIXELS: f32 = 48.0;
/// Largest depth-of-field blur radius, in display pixels.
const MAX_COC_PIXELS: f32 = 24.0;

/// What the lens passes read besides their input.
pub(crate) struct LensInputs {
    /// The depth buffer (render resolution).
    pub(crate) depth: TextureId,
    /// The G-buffer's motion vectors (render resolution).
    pub(crate) motion: TextureId,
    /// The display size, in pixels: the size of the input and the output.
    pub(crate) size: (u32, u32),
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
}

impl Lens {
    pub(crate) fn new(device: &mut Device, pipelines: &mut Pipelines) -> Result<Self> {
        Ok(Self {
            depth_of_field: pipelines.compute(device, "post/depth_of_field.hlsl")?,
            motion_blur: pipelines.compute(device, "post/motion_blur.hlsl")?,
        })
    }

    /// Adds whichever lens effects `settings` turn on to `graph`, applied to
    /// `color`, and returns the texture that will hold the result (`color`
    /// itself when they are all off).
    pub(crate) fn add_passes<'a>(
        &self,
        graph: &mut RenderGraph<'a, Device>,
        pipelines: &'a Pipelines,
        settings: &RenderSettings,
        color: TextureId,
        inputs: &LensInputs,
    ) -> TextureId {
        let (width, height) = inputs.size;
        let (depth, motion) = (inputs.depth, inputs.motion);
        let usage = TextureUsage::SAMPLED | TextureUsage::STORAGE;
        let target = |graph: &mut RenderGraph<'a, Device>, name: &str| {
            graph.create_texture(TextureDesc::new_2d(
                name,
                width,
                height,
                Format::Rgba16Float,
                usage,
            ))
        };
        let mut current = color;

        if let Some(lens) = settings.depth_of_field {
            let output = target(graph, "depth of field");
            let pipeline = self.depth_of_field;
            let input = current;
            graph.pass("Depth of field").read(input).read(depth).write(output).run(move |pass| {
                let (input, depth, output) =
                    (pass.texture(input), pass.texture(depth), pass.texture(output));
                let device = pass.backend();
                let focal_length = lens.focal_length.max(1.0) * 0.001;
                device.set_pass_constants(&DepthOfFieldPass {
                    input: device.texture_srv(input),
                    output: device.texture_uav(output, 0),
                    depth: device.texture_srv(depth),
                    _pad: 0,
                    focus: lens.focus_distance,
                    aperture: focal_length / lens.f_number.max(0.5),
                    focal_length,
                    max_pixels: MAX_COC_PIXELS,
                })?;
                device.dispatch_2d(pipelines.get(pipeline), width, height, 8);
                Ok(())
            });
            current = output;
        }
        let blur = settings.motion_blur.clamp(0.0, 1.0);
        if blur > 0.0 {
            let output = target(graph, "motion blur");
            let pipeline = self.motion_blur;
            let input = current;
            graph.pass("Motion blur").read(input).read(depth).read(motion).write(output).run(
                move |pass| {
                    let (input, output) = (pass.texture(input), pass.texture(output));
                    let (depth, motion) = (pass.texture(depth), pass.texture(motion));
                    let device = pass.backend();
                    device.set_pass_constants(&MotionBlurPass {
                        input: device.texture_srv(input),
                        output: device.texture_uav(output, 0),
                        depth: device.texture_srv(depth),
                        motion: device.texture_srv(motion),
                        shutter: blur,
                        max_pixels: MAX_MOTION_PIXELS,
                        _pad: [0.0; 2],
                    })?;
                    device.dispatch_2d(pipelines.get(pipeline), width, height, 8);
                    Ok(())
                },
            );
            current = output;
        }
        current
    }
}
