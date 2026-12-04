//! Passes for what lies between the camera and the scene: ground fog with
//! light shafts, falling rain and snow, and the water around a camera that
//! has gone under.
//!
//! What the weather is comes from [`Environment::fog`](tarn_scene::Environment::fog)
//! and [`Environment::precipitation`](tarn_scene::Environment::precipitation),
//! usually filled by a [`Climate`](tarn_scene::Climate). The shaders are
//! `shaders/weather/fog.hlsl`, `shaders/weather/precipitation.hlsl` and
//! `shaders/water/underwater_view.hlsl`.

use bytemuck::{Pod, Zeroable};
use tarn_core::{Handle, Result};
use tarn_rhi::*;

use crate::pipelines::{PipelineId, Pipelines};

/// Root constants shared by both passes.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Pass {
    depth: u32,
    color: u32,
    steps: u32,
    shadows: u32,
}

/// The weather passes' pipelines.
pub(crate) struct WeatherPasses {
    fog: PipelineId,
    precipitation: PipelineId,
    underwater: PipelineId,
}

impl WeatherPasses {
    pub(crate) fn new(device: &mut Device, pipelines: &mut Pipelines) -> Result<Self> {
        Ok(Self {
            fog: pipelines.compute(device, "weather/fog.hlsl")?,
            precipitation: pipelines.compute(device, "weather/precipitation.hlsl")?,
            underwater: pipelines.compute(device, "water/underwater_view.hlsl")?,
        })
    }

    /// Adds fog to `color` (exposed radiance at render resolution), given
    /// the frame's `depth`. `steps` is the number of samples along each
    /// view ray; `shadows` traces a shadow ray at each for light shafts.
    pub(crate) fn fog(
        &self,
        device: &mut Device,
        pipelines: &Pipelines,
        [depth, color]: [Handle<Texture>; 2],
        steps: u32,
        shadows: bool,
    ) -> Result<()> {
        let scope = device.begin_scope("Fog");
        device.read_textures(&[depth]);
        device.write_textures(&[color]);
        device.set_pass_constants(&Pass {
            depth: device.texture_srv(depth),
            color: device.texture_uav(color, 0),
            steps,
            shadows: u32::from(shadows),
        })?;
        let desc = device.texture_desc(color);
        let (width, height) = (desc.width, desc.height);
        device.dispatch_2d(pipelines.get(self.fog), width, height, 8);
        device.end_scope(scope);
        Ok(())
    }

    /// Draws rain and snow over `color` (exposed radiance, usually at display
    /// resolution), stopping at the surfaces in `depth` (render resolution).
    pub(crate) fn precipitation(
        &self,
        device: &mut Device,
        pipelines: &Pipelines,
        [depth, color]: [Handle<Texture>; 2],
    ) -> Result<()> {
        let scope = device.begin_scope("Rain and snow");
        device.read_textures(&[depth]);
        device.write_textures(&[color]);
        device.set_pass_constants(&Pass {
            depth: device.texture_srv(depth),
            color: device.texture_uav(color, 0),
            steps: 0,
            shadows: 0,
        })?;
        let desc = device.texture_desc(color);
        let (width, height) = (desc.width, desc.height);
        device.dispatch_2d(pipelines.get(self.precipitation), width, height, 8);
        device.end_scope(scope);
        Ok(())
    }

    /// Dims and tints `color` (exposed radiance at render resolution) by the
    /// water between the camera and each surface in `depth`, if the camera
    /// is under water (the shader checks; it leaves `color` alone otherwise).
    pub(crate) fn underwater(
        &self,
        device: &mut Device,
        pipelines: &Pipelines,
        [depth, color]: [Handle<Texture>; 2],
    ) -> Result<()> {
        let scope = device.begin_scope("Under water");
        device.read_textures(&[depth]);
        device.write_textures(&[color]);
        device.set_pass_constants(&Pass {
            depth: device.texture_srv(depth),
            color: device.texture_uav(color, 0),
            steps: 0,
            shadows: 0,
        })?;
        let desc = device.texture_desc(color);
        let (width, height) = (desc.width, desc.height);
        device.dispatch_2d(pipelines.get(self.underwater), width, height, 8);
        device.end_scope(scope);
        Ok(())
    }
}
