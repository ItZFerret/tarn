//! AMD FSR Ray Regeneration as an alternative to Tarn's own denoiser for the
//! hybrid integrator (see `RenderSettings::ray_regeneration`).
//!
//! The trace pass's three signals map onto the SDK's:
//!
//! | Tarn (`targets.noisy`) | Ray Regeneration |
//! | --- | --- |
//! | sun visibility | dominant light visibility |
//! | indirect diffuse | indirect diffuse |
//! | indirect specular | indirect specular |
//!
//! A small compute pass (`shaders/denoise/ray_regeneration_inputs.hlsl`)
//! first turns what the G-buffer and the trace pass hold into the encodings
//! the SDK wants. The denoised signals land in `targets.filter[0]`, where
//! Tarn's own denoiser leaves its result, so the composite pass and next
//! frame's trace pass find them in the usual place.

use bytemuck::{Pod, Zeroable};
use tarn_core::Result;
use tarn_core::math::*;
use tarn_fsr::{DenoiseFrame, DenoiseSignal, Denoiser};
use tarn_rhi::*;
use tracing::{info, warn};

use crate::frame::FrameConstants;
use crate::pipelines::{PipelineId, Pipelines};
use crate::renderer::Renderer;
use crate::targets::{GBufferIndices, Signals};

/// Absolute linear depths the denoiser works on; the sky is written beyond
/// them so it is passed through.
const DEPTH_BOUNDS: [f32; 2] = [0.0, 60_000.0];

/// The Ray Regeneration context and what the renderer remembers about it.
pub(crate) struct RayRegeneration {
    denoiser: Option<Denoiser>,
    /// Set when the context could not be created, so Tarn's denoiser is used
    /// for the rest of the run instead of retrying every frame.
    unavailable: bool,
    /// Whether the previous frame was denoised by Ray Regeneration.
    active: bool,
    inputs: PipelineId,
}

impl RayRegeneration {
    /// Compiles the input pass. The context itself is created the first time
    /// it is needed.
    pub(crate) fn new(device: &mut Device, pipelines: &mut Pipelines) -> Result<Self> {
        Ok(Self {
            denoiser: None,
            unavailable: false,
            active: false,
            inputs: pipelines.compute(device, "denoise/ray_regeneration_inputs.hlsl")?,
        })
    }

    /// Drops the context, to be created again at the next render size. The
    /// GPU must be done with it.
    pub(crate) fn release(&mut self) {
        self.denoiser = None;
        self.active = false;
    }

    /// Whether Ray Regeneration can denoise a frame of `size` pixels,
    /// creating the context if there is none yet.
    fn ready(&mut self, device: &Device, size: [u32; 2]) -> bool {
        if self.unavailable {
            return false;
        }
        if self.denoiser.as_ref().is_some_and(|denoiser| denoiser.max_render_size() == size) {
            return true;
        }
        self.denoiser = None;
        match Denoiser::new(device, size) {
            Ok(denoiser) => {
                info!(
                    version = denoiser.provider(),
                    width = size[0],
                    height = size[1],
                    "AMD FSR Ray Regeneration enabled"
                );
                self.denoiser = Some(denoiser);
                true
            }
            Err(error) => {
                warn!("{error}; denoising with Tarn's denoiser instead of FSR Ray Regeneration");
                self.unavailable = true;
                false
            }
        }
    }
}

impl Renderer {
    /// Whether this frame's lighting should be denoised by Ray Regeneration.
    /// Forgets the built-in denoiser's history when switching back to it,
    /// since it was not kept up while Ray Regeneration ran.
    pub(crate) fn use_ray_regeneration(&mut self, device: &Device) -> bool {
        let size = [self.targets.width, self.targets.height];
        let wanted = self.settings.denoise && self.settings.ray_regeneration;
        let used = wanted && self.ray_regeneration.ready(device, size);
        if !used && self.ray_regeneration.active {
            self.ray_regeneration.active = false;
            self.has_history = false;
        }
        used
    }

    /// Gives up on Ray Regeneration for the rest of the run after a frame
    /// failed. The context is kept until the next resize, since earlier
    /// frames on the GPU may still be using it.
    pub(crate) fn ray_regeneration_failed(&mut self, error: &tarn_core::Error) {
        warn!("{error}; denoising with Tarn's denoiser instead of FSR Ray Regeneration");
        self.ray_regeneration.unavailable = true;
        self.ray_regeneration.active = false;
        self.has_history = false;
    }

    /// Denoises `targets.noisy` with Ray Regeneration and returns the result.
    pub(crate) fn ray_regeneration_passes(
        &mut self,
        device: &mut Device,
        frame: &FrameConstants,
    ) -> Result<Signals> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Inputs {
            gbuffer: GBufferIndices,
            signals: [u32; 3],
            linear_depth: u32,
            view_depth: u32,
            diffuse_albedo: u32,
            specular_albedo: u32,
            normals: u32,
        }

        let scope = device.begin_scope("Ray Regeneration");
        let targets = &self.targets;
        let (width, height) = (targets.width, targets.height);
        let current = self.frame_index as usize & 1;
        let inputs = targets.ray_regeneration;

        targets.read_gbuffer(device);
        device.write_textures(&targets.noisy.all());
        device.write_textures(&inputs.all());
        device.write_textures(&[targets.view_depth[current]]);
        device.set_pass_constants(&Inputs {
            gbuffer: targets.gbuffer_indices(device),
            signals: targets.noisy.all().map(|texture| device.texture_uav(texture, 0)),
            linear_depth: device.texture_uav(inputs.linear_depth, 0),
            view_depth: device.texture_uav(targets.view_depth[current], 0),
            diffuse_albedo: device.texture_uav(inputs.diffuse_albedo, 0),
            specular_albedo: device.texture_uav(inputs.specular_albedo, 0),
            normals: device.texture_uav(inputs.normals, 0),
        })?;
        device.dispatch_2d(self.pipelines.get(self.ray_regeneration.inputs), width, height, 8);

        // The frame constants hold the jittered projection; undo the jitter
        // the way `Renderer::render` applied it.
        let jitter = [frame.jitter.x, frame.jitter.y];
        let jitter_shift =
            vec3(2.0 * jitter[0] / width as f32, -2.0 * jitter[1] / height as f32, 0.0);
        let projection = Mat4::from_translation(-jitter_shift) * frame.proj;
        let camera_delta = frame.prev_camera_position.truncate() - frame.camera_position.truncate();
        let output = targets.filter[0];
        let signal = |input, output| DenoiseSignal { input, output };
        let denoise = DenoiseFrame {
            linear_depth: inputs.linear_depth,
            motion: targets.motion,
            normals: inputs.normals,
            diffuse_albedo: inputs.diffuse_albedo,
            specular_albedo: inputs.specular_albedo,
            visibility: signal(targets.noisy.visibility, output.visibility),
            diffuse: signal(targets.noisy.diffuse, output.diffuse),
            specular: signal(targets.noisy.specular, output.specular),
            light_direction: (-frame.sun_direction.truncate()).to_array(),
            // Pre-exposed, like the radiance signals.
            light_emission: (frame.sun_illuminance.truncate() * frame.exposure).to_array(),
            light_angular_radius: frame.sun_illuminance.w,
            // The G-buffer's motion is previous minus current texture
            // coordinate, and previous minus current distance along the view
            // direction, which is the negative of signed (view-space z) depth.
            motion_scale: [1.0, 1.0, -1.0],
            jitter,
            camera_delta: camera_delta.to_array(),
            view: frame.view.to_cols_array(),
            projection: projection.to_cols_array(),
            depth_bounds: DEPTH_BOUNDS,
            render_size: [width, height],
            frame_index: frame.frame_index,
            reset: !self.has_history || !self.ray_regeneration.active,
        };
        let result = match &mut self.ray_regeneration.denoiser {
            Some(denoiser) => denoiser.denoise(device, &denoise),
            None => Ok(()),
        };
        device.end_scope(scope);
        result?;

        self.ray_regeneration.active = true;
        self.has_history = true;
        Ok(output)
    }
}
