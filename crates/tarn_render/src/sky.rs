//! The atmosphere's lookup tables. The model itself is documented in
//! `shaders/sky/atmosphere.hlsl`.

use bytemuck::{Pod, Zeroable};
use tarn_core::{Handle, Result};
use tarn_rhi::*;
use tarn_scene::Atmosphere;

use crate::pipelines::{PipelineId, Pipelines};

const TRANSMITTANCE_SIZE: (u32, u32) = (256, 64);
const MULTISCATTER_SIZE: (u32, u32) = (32, 32);
const SKY_VIEW_SIZE: (u32, u32) = (256, 128);
const AERIAL_SIZE: u32 = 32;

/// Pass constants shared by all four table shaders.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Pass {
    output: u32,
    _pad: [u32; 3],
}

/// The sky's lookup tables and the pipelines that fill them.
pub(crate) struct Sky {
    transmittance: Handle<Texture>,
    multiscatter: Handle<Texture>,
    sky_view: Handle<Texture>,
    aerial: Handle<Texture>,
    transmittance_pipeline: PipelineId,
    multiscatter_pipeline: PipelineId,
    sky_view_pipeline: PipelineId,
    aerial_pipeline: PipelineId,
    /// The atmosphere the slow tables were last computed for.
    baked: Option<Atmosphere>,
}

impl Sky {
    pub(crate) fn new(device: &mut Device, pipelines: &mut Pipelines) -> Result<Self> {
        let usage = TextureUsage::SAMPLED | TextureUsage::STORAGE;
        let table = |device: &mut Device, name: &str, (width, height): (u32, u32)| {
            device.create_texture(&TextureDesc::new_2d(
                name,
                width,
                height,
                Format::Rgba16Float,
                usage,
            ))
        };
        Ok(Self {
            transmittance: table(device, "sky transmittance", TRANSMITTANCE_SIZE)?,
            multiscatter: table(device, "sky multiscatter", MULTISCATTER_SIZE)?,
            sky_view: table(device, "sky view", SKY_VIEW_SIZE)?,
            aerial: device.create_texture(&TextureDesc::new_3d(
                "aerial perspective",
                AERIAL_SIZE,
                AERIAL_SIZE,
                AERIAL_SIZE,
                Format::Rgba16Float,
                usage,
            ))?,
            transmittance_pipeline: pipelines.compute(device, "sky/transmittance_lut.hlsl")?,
            multiscatter_pipeline: pipelines.compute(device, "sky/multiscatter_lut.hlsl")?,
            sky_view_pipeline: pipelines.compute(device, "sky/sky_view_lut.hlsl")?,
            aerial_pipeline: pipelines.compute(device, "sky/aerial_perspective.hlsl")?,
            baked: None,
        })
    }

    /// Bindless indices of the transmittance, multiple-scattering and sky-view
    /// tables and the aerial perspective volume, in frame-constant order.
    pub(crate) fn indices(&self, device: &Device) -> [u32; 4] {
        [self.transmittance, self.multiscatter, self.sky_view, self.aerial]
            .map(|texture| device.texture_srv(texture))
    }

    /// Forces the slow tables to be recomputed (after a shader reload).
    pub(crate) fn invalidate(&mut self) {
        self.baked = None;
    }

    /// Brings the tables up to date. The frame constants must already be set:
    /// the shaders read the sun, camera and atmosphere from them.
    pub(crate) fn update(
        &mut self,
        device: &mut Device,
        pipelines: &Pipelines,
        atmosphere: &Atmosphere,
    ) -> Result<()> {
        let scope = device.begin_scope("Sky");
        let fill = |device: &mut Device, texture, pipeline, groups: [u32; 3]| -> Result<()> {
            device.write_textures(&[texture]);
            device.set_pass_constants(&Pass {
                output: device.texture_uav(texture, 0),
                _pad: [0; 3],
            })?;
            device.dispatch(pipelines.get(pipeline), groups);
            device.read_textures(&[texture]);
            Ok(())
        };
        let groups = |(width, height): (u32, u32)| [width.div_ceil(8), height.div_ceil(8), 1];

        // These two depend only on the air itself, not on the sun or camera.
        if self.baked != Some(*atmosphere) {
            fill(
                device,
                self.transmittance,
                self.transmittance_pipeline,
                groups(TRANSMITTANCE_SIZE),
            )?;
            fill(device, self.multiscatter, self.multiscatter_pipeline, groups(MULTISCATTER_SIZE))?;
            self.baked = Some(*atmosphere);
        }
        fill(device, self.sky_view, self.sky_view_pipeline, groups(SKY_VIEW_SIZE))?;
        // One thread per column of the volume; each walks its column front to back.
        fill(device, self.aerial, self.aerial_pipeline, groups((AERIAL_SIZE, AERIAL_SIZE)))?;
        device.end_scope(scope);
        Ok(())
    }
}
