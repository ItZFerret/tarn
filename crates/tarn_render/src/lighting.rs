//! Lighting passes: the hybrid ray-traced integrator with its denoiser, and
//! the reference path tracer.

use bytemuck::{Pod, Zeroable};
use tarn_core::{Handle, Result};
use tarn_rhi::*;

use crate::clouds::CloudLayer;
use crate::frame::FrameConstants;
use crate::radiance_cache::{CacheBindings, TraceCache};
use crate::renderer::Renderer;
use crate::targets::{GBufferIndices, Signals};

fn signal_srvs(device: &Device, signals: &Signals) -> [u32; 3] {
    signals.all().map(|texture| device.texture_srv(texture))
}

fn signal_uavs(device: &Device, signals: &Signals) -> [u32; 3] {
    signals.all().map(|texture| device.texture_uav(texture, 0))
}

/// Bindless indices of the screen-space cloud color and distance textures,
/// or `u32::MAX` twice when there are no clouds.
fn cloud_indices(device: &Device, clouds: Option<CloudLayer>) -> [u32; 2] {
    clouds.map_or([u32::MAX; 2], |clouds| {
        [device.texture_srv(clouds.color), device.texture_srv(clouds.distance)]
    })
}

impl Renderer {
    /// Traces, denoises and composites the hybrid integrator's lighting into
    /// `targets.scene_color`. `frame` is what was set as this frame's
    /// constants; AMD FSR Ray Regeneration needs the camera from it.
    pub(crate) fn hybrid_lighting(
        &mut self,
        device: &mut Device,
        clouds: Option<CloudLayer>,
        frame: &FrameConstants,
    ) -> Result<()> {
        // Decided before tracing: switching denoisers can invalidate the
        // history the trace pass reuses.
        let ray_regeneration = self.use_ray_regeneration(device);
        #[cfg(feature = "radiance-cache")]
        let cache = self.prepare_radiance_cache(device, frame)?;
        #[cfg(not(feature = "radiance-cache"))]
        let cache = TraceCache::disabled();
        self.trace_pass(device, &cache)?;
        if self.settings.checkerboard {
            self.checkerboard_fill_pass(device)?;
        }
        #[cfg(feature = "radiance-cache")]
        if cache.enabled()
            && let Err(error) = self.radiance_cache_passes(device, frame, &cache)
        {
            self.radiance_cache_failed(&error);
        }
        let denoised = if !self.settings.denoise {
            self.has_history = false;
            self.targets.noisy
        } else if ray_regeneration {
            match self.ray_regeneration_passes(device, frame) {
                Ok(denoised) => denoised,
                Err(error) => {
                    self.ray_regeneration_failed(&error);
                    self.denoise_passes(device)?
                }
            }
        } else {
            self.denoise_passes(device)?
        };
        let local =
            self.local_lights.render(device, &self.pipelines, &self.targets, self.frame_index)?;
        self.composite_pass(device, denoised, clouds, local)
    }

    /// Traces this frame's noisy signals into `targets.noisy`. With `cache`
    /// enabled, paths end early and leave queries for the radiance cache.
    fn trace_pass(&mut self, device: &mut Device, cache: &TraceCache) -> Result<()> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Pass {
            gbuffer: GBufferIndices,
            out: [u32; 3],
            prev_diffuse: u32,
            prev_depth: u32,
            has_history: u32,
            bounces: u32,
            cache_handovers: [u32; 2],
            checkerboard: u32,
            _pad: [u32; 2],
            cache: CacheBindings,
        }
        let scope = device.begin_scope("Trace");
        let targets = &self.targets;
        let previous = (self.frame_index as usize + 1) & 1;
        targets.read_gbuffer(device);
        // Last frame's fully denoised diffuse light lives in filter[0] until
        // this frame's filter overwrites it.
        device.read_textures(&[targets.filter[0].diffuse, targets.view_depth[previous]]);
        device.write_textures(&targets.noisy.all());
        device.set_pass_constants(&Pass {
            gbuffer: targets.gbuffer_indices(device),
            out: signal_uavs(device, &targets.noisy),
            prev_diffuse: device.texture_srv(targets.filter[0].diffuse),
            prev_depth: device.texture_srv(targets.view_depth[previous]),
            has_history: u32::from(self.has_history),
            bounces: match self.settings.lighting {
                crate::LightingMode::PathTraced => self.settings.path_bounces.clamp(1, 16),
                _ => 1,
            },
            cache_handovers: cache.handovers,
            checkerboard: u32::from(self.settings.checkerboard),
            _pad: [0; 2],
            cache: cache.bindings,
        })?;
        device.dispatch_2d(self.pipelines.get(self.trace), targets.width, targets.height, 8);
        device.end_scope(scope);
        Ok(())
    }

    /// Fills in the pixels a checkerboard trace pass skipped, from their
    /// traced neighbors.
    fn checkerboard_fill_pass(&mut self, device: &mut Device) -> Result<()> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Pass {
            gbuffer: GBufferIndices,
            signals: [u32; 3],
            _pad: u32,
        }
        let scope = device.begin_scope("Checkerboard fill");
        let targets = &self.targets;
        targets.read_gbuffer(device);
        device.write_textures(&targets.noisy.all());
        device.set_pass_constants(&Pass {
            gbuffer: targets.gbuffer_indices(device),
            signals: signal_uavs(device, &targets.noisy),
            _pad: 0,
        })?;
        let pipeline = self.pipelines.get(self.checkerboard_fill);
        device.dispatch_2d(pipeline, targets.width, targets.height, 8);
        device.end_scope(scope);
        Ok(())
    }

    /// Runs the built-in denoiser and returns the cleaned-up signals.
    fn denoise_passes(&mut self, device: &mut Device) -> Result<Signals> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Temporal {
            gbuffer: GBufferIndices,
            noisy: [u32; 3],
            history: [u32; 3],
            prev_depth: u32,
            prev_normal: u32,
            out: [u32; 3],
            out_depth: u32,
            has_history: u32,
            _pad: [u32; 3],
        }
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Atrous {
            gbuffer: GBufferIndices,
            input: [u32; 3],
            output: [u32; 3],
            step: u32,
            _pad: u32,
        }

        let scope = device.begin_scope("Denoise");
        let targets = &self.targets;
        let (width, height) = (targets.width, targets.height);
        let current = self.frame_index as usize & 1;
        let previous = current ^ 1;
        let gbuffer = targets.gbuffer_indices(device);

        // Temporal accumulation: noisy + history[previous] -> history[current].
        device.read_textures(&targets.noisy.all());
        device.read_textures(&targets.history[previous].all());
        device.read_textures(&[targets.view_depth[previous], targets.prev_normal]);
        device.write_textures(&targets.history[current].all());
        device.write_textures(&[targets.view_depth[current]]);
        device.set_pass_constants(&Temporal {
            gbuffer,
            noisy: signal_srvs(device, &targets.noisy),
            history: signal_srvs(device, &targets.history[previous]),
            prev_depth: device.texture_srv(targets.view_depth[previous]),
            prev_normal: device.texture_srv(targets.prev_normal),
            out: signal_uavs(device, &targets.history[current]),
            out_depth: device.texture_uav(targets.view_depth[current], 0),
            has_history: u32::from(self.has_history),
            _pad: [0; 3],
        })?;
        device.dispatch_2d(self.pipelines.get(self.temporal), width, height, 8);

        // Spatial filter, three passes with a doubling step. The chain is
        // arranged to end in filter[0].
        let chain = [
            (targets.history[current], targets.filter[0], 1),
            (targets.filter[0], targets.filter[1], 2),
            (targets.filter[1], targets.filter[0], 4),
        ];
        for (input, output, step) in chain {
            device.read_textures(&input.all());
            device.write_textures(&output.all());
            device.set_pass_constants(&Atrous {
                gbuffer,
                input: signal_srvs(device, &input),
                output: signal_uavs(device, &output),
                step,
                _pad: 0,
            })?;
            device.dispatch_2d(self.pipelines.get(self.atrous), width, height, 8);
        }

        // Keep this frame's normals to validate history next frame.
        device.copy_texture(targets.normal_roughness, targets.prev_normal);
        self.has_history = true;
        device.end_scope(scope);
        Ok(self.targets.filter[0])
    }

    fn composite_pass(
        &mut self,
        device: &mut Device,
        lighting: Signals,
        clouds: Option<CloudLayer>,
        local_lights: Option<Handle<Texture>>,
    ) -> Result<()> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Pass {
            gbuffer: GBufferIndices,
            lighting: [u32; 3],
            output: u32,
            debug_view: u32,
            clouds: [u32; 2],
            local_lights: u32,
        }
        let scope = device.begin_scope("Composite");
        let targets = &self.targets;
        targets.read_gbuffer(device);
        device.read_textures(&lighting.all());
        device.write_textures(&[targets.scene_color]);
        device.set_pass_constants(&Pass {
            gbuffer: targets.gbuffer_indices(device),
            lighting: signal_srvs(device, &lighting),
            output: device.texture_uav(targets.scene_color, 0),
            debug_view: self.settings.debug_view as u32,
            clouds: cloud_indices(device, clouds),
            local_lights: local_lights.map_or(u32::MAX, |texture| device.texture_srv(texture)),
        })?;
        device.dispatch_2d(self.pipelines.get(self.composite), targets.width, targets.height, 8);
        device.end_scope(scope);
        Ok(())
    }

    /// Adds one sample per pixel to the reference renderer's running average
    /// in `targets.accumulation`.
    pub(crate) fn reference_lighting(
        &mut self,
        device: &mut Device,
        clouds: Option<CloudLayer>,
    ) -> Result<()> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Pass {
            accumulation: u32,
            sample_index: u32,
            max_bounces: u32,
            trace_clouds: u32,
            clouds: [u32; 2],
            _pad1: [u32; 2],
        }
        let scope = device.begin_scope("Path trace");
        let targets = &self.targets;
        device.write_textures(&[targets.accumulation]);
        device.set_pass_constants(&Pass {
            accumulation: device.texture_uav(targets.accumulation, 0),
            sample_index: self.reference_samples,
            max_bounces: self.settings.reference_bounces,
            trace_clouds: u32::from(self.settings.reference_clouds),
            clouds: cloud_indices(device, clouds),
            _pad1: [0; 2],
        })?;
        device.dispatch_2d(self.pipelines.get(self.path_trace), targets.width, targets.height, 8);
        self.reference_samples += 1;
        device.end_scope(scope);
        Ok(())
    }
}
