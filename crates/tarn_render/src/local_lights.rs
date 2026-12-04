//! Local lights (lamps, lanterns, fires) on the GPU, and the ReSTIR passes
//! that light the screen with them.
//!
//! [`Renderer::set_lights`](crate::Renderer::set_lights) uploads the lights.
//! Each frame of the hybrid and path-traced integrators then runs two
//! passes (`shaders/lighting/restir.hlsl`): one picks a light per pixel from
//! random candidates and last frame's pick, the next shares picks between
//! neighbors and traces one shadow ray. The composite pass adds the result.
//! Rays that bounce (reflections, indirect light, the reference path
//! tracer) light their hits with one random light each instead
//! (`shade_local_lights` in `shaders/lighting/shade_hit.hlsl`).

use bytemuck::{Pod, Zeroable};
use tarn_core::{Handle, Result};
use tarn_rhi::*;
use tarn_scene::Light;
use tarn_shader::ShaderDesc;

use crate::pipelines::{PipelineId, Pipelines};
use crate::targets::{GBufferIndices, Targets};

/// Random lights each pixel tries per frame before reuse.
const CANDIDATES: u32 = 8;

/// Mirrors `LocalLight` in `shaders/lighting/lights.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuLight {
    position: [f32; 3],
    radius: f32,
    intensity: [f32; 3],
    range: f32,
    direction: [f32; 3],
    cos_outer: f32,
    cos_inner: f32,
    _pad: [f32; 3],
}

impl GpuLight {
    fn new(light: &Light) -> Self {
        let (direction, cos_outer, cos_inner) = match light.spot {
            Some(spot) => {
                let outer = spot.outer_angle.max(1e-3);
                let inner = spot.inner_angle.clamp(0.0, outer * 0.999);
                (spot.direction.normalize_or_zero().to_array(), outer.cos(), inner.cos())
            }
            None => ([0.0, -1.0, 0.0], -2.0, -1.0),
        };
        Self {
            position: light.position.to_array(),
            radius: light.radius.max(1e-3),
            intensity: light.radiant().max(tarn_core::math::Vec3::ZERO).to_array(),
            range: light.range.max(1e-3),
            direction,
            cos_outer,
            cos_inner,
            _pad: [0.0; 3],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Pass {
    gbuffer: GBufferIndices,
    previous: u32,
    output: u32,
    has_history: u32,
    candidates: u32,
}

/// The lights' buffer, the reservoirs and the passes' pipelines.
pub(crate) struct LocalLights {
    buffer: Option<Handle<Buffer>>,
    count: u32,
    /// Reservoirs, alternating between frames.
    reservoirs: Vec<Handle<Texture>>,
    /// The light the passes found, exposed.
    radiance: Option<Handle<Texture>>,
    size: (u32, u32),
    /// Whether last frame's reservoirs are valid.
    has_history: bool,
    candidates: PipelineId,
    spatial: PipelineId,
}

impl LocalLights {
    pub(crate) fn new(device: &mut Device, pipelines: &mut Pipelines) -> Result<Self> {
        Ok(Self {
            buffer: None,
            count: 0,
            reservoirs: Vec::new(),
            radiance: None,
            size: (0, 0),
            has_history: false,
            candidates: pipelines.compute(device, "lighting/restir.hlsl")?,
            spatial: pipelines.compute_with(
                device,
                ShaderDesc::compute("lighting/restir.hlsl").define("RESTIR_SPATIAL", "1"),
            )?,
        })
    }

    /// Replaces the lights.
    pub(crate) fn set(&mut self, device: &mut Device, lights: &[Light]) -> Result<()> {
        if let Some(buffer) = self.buffer.take() {
            device.destroy_buffer(buffer);
        }
        self.count = lights.len() as u32;
        if lights.is_empty() {
            return Ok(());
        }
        let data: Vec<GpuLight> = lights.iter().map(GpuLight::new).collect();
        let buffer = device.create_buffer_with_data(
            &BufferDesc::structured(
                "local lights",
                data.len() as u64,
                size_of::<GpuLight>() as u32,
                BufferUsage::SHADER_READ,
            ),
            bytemuck::cast_slice(&data),
        )?;
        device.transition_buffer(buffer, ResourceState::ShaderRead);
        self.buffer = Some(buffer);
        // Stored picks refer to the old list.
        self.has_history = false;
        Ok(())
    }

    /// `(buffer, count)` for the frame constants: the lights' bindless index
    /// (`u32::MAX` if there are none) and how many there are.
    pub(crate) fn constants(&self, device: &Device) -> (u32, u32) {
        match self.buffer {
            Some(buffer) => (device.buffer_srv(buffer), self.count),
            None => (u32::MAX, 0),
        }
    }

    fn resize(&mut self, device: &mut Device, width: u32, height: u32) -> Result<()> {
        if self.size == (width, height) && self.radiance.is_some() {
            return Ok(());
        }
        for texture in self.reservoirs.drain(..).chain(self.radiance.take()) {
            device.destroy_texture(texture);
        }
        let usage = TextureUsage::SAMPLED | TextureUsage::STORAGE;
        for name in ["reservoirs 0", "reservoirs 1"] {
            self.reservoirs.push(device.create_texture(&TextureDesc::new_2d(
                name,
                width,
                height,
                Format::Rgba32Float,
                usage,
            ))?);
        }
        self.radiance = Some(device.create_texture(&TextureDesc::new_2d(
            "local light",
            width,
            height,
            Format::Rgba16Float,
            usage,
        ))?);
        self.size = (width, height);
        self.has_history = false;
        Ok(())
    }

    /// Runs the ReSTIR passes over the G-buffer in `targets` and returns the
    /// texture holding the local lights' direct light (exposed), or `None`
    /// when there are no lights.
    pub(crate) fn render(
        &mut self,
        device: &mut Device,
        pipelines: &Pipelines,
        targets: &Targets,
        frame_index: u32,
    ) -> Result<Option<Handle<Texture>>> {
        if self.count == 0 {
            self.has_history = false;
            return Ok(None);
        }
        let (width, height) = (targets.width, targets.height);
        self.resize(device, width, height)?;
        let Some(radiance) = self.radiance else {
            return Ok(None);
        };
        let scope = device.begin_scope("Local lights");
        let current = self.reservoirs[frame_index as usize & 1];
        let previous = self.reservoirs[(frame_index as usize + 1) & 1];
        let gbuffer = targets.gbuffer_indices(device);
        targets.read_gbuffer(device);

        device.read_textures(&[previous]);
        device.write_textures(&[current]);
        device.set_pass_constants(&Pass {
            gbuffer,
            previous: device.texture_srv(previous),
            output: device.texture_uav(current, 0),
            has_history: u32::from(self.has_history),
            candidates: CANDIDATES,
        })?;
        device.dispatch_2d(pipelines.get(self.candidates), width, height, 8);

        device.read_textures(&[current]);
        device.write_textures(&[radiance]);
        device.set_pass_constants(&Pass {
            gbuffer,
            previous: device.texture_srv(current),
            output: device.texture_uav(radiance, 0),
            has_history: 0,
            candidates: CANDIDATES,
        })?;
        device.dispatch_2d(pipelines.get(self.spatial), width, height, 8);
        device.read_textures(&[radiance]);
        device.end_scope(scope);
        self.has_history = true;
        Ok(Some(radiance))
    }
}
