//! Volumetric clouds: the noise they are made of, their shadow on the world,
//! and the passes that render them. The model is documented in
//! `shaders/clouds/clouds.hlsl`.

use bytemuck::{Pod, Zeroable};
use tarn_core::math::*;
use tarn_core::{Handle, Result};
use tarn_rhi::*;
use tarn_scene::Clouds;

use crate::pipelines::{PipelineId, Pipelines};

const BASE_NOISE_SIZE: u32 = 128;
const DETAIL_NOISE_SIZE: u32 = 32;
const SHADOW_MAP_SIZE: u32 = 1024;
/// Width in meters of the square of ground the shadow map covers.
const SHADOW_MAP_EXTENT: f32 = 24_000.0;
const ENVIRONMENT_SIZE: (u32, u32) = (512, 192);

/// The cloud-related fields of the frame constants.
pub(crate) struct CloudConstants {
    /// Bindless indices: base noise, detail noise, shadow map, environment.
    pub(crate) textures: [u32; 4],
    pub(crate) layer: Vec4,
    pub(crate) wind: Vec4,
    pub(crate) shadow: Vec4,
}

/// What the cloud passes hand to the passes that composite them.
#[derive(Clone, Copy)]
pub(crate) struct CloudLayer {
    /// Radiance (rgb) and transmittance (a) of the clouds on screen, at half
    /// resolution.
    pub(crate) color: Handle<Texture>,
    /// Distance to those clouds in kilometers.
    pub(crate) distance: Handle<Texture>,
}

/// Cloud textures and pipelines.
pub(crate) struct CloudSystem {
    base_noise: Handle<Texture>,
    detail_noise: Handle<Texture>,
    shadow_map: Handle<Texture>,
    environment: Handle<Texture>,
    march_color: Handle<Texture>,
    march_distance: Handle<Texture>,
    history: [Handle<Texture>; 2],
    /// Size of the screen-space cloud textures (half the render size).
    width: u32,
    height: u32,

    noise_pipeline: PipelineId,
    shadow_pipeline: PipelineId,
    environment_pipeline: PipelineId,
    march_pipeline: PipelineId,
    temporal_pipeline: PipelineId,

    noise_ready: bool,
    environment_ready: bool,
    has_history: bool,
    parity: usize,
    /// How far the wind has carried the clouds since the start, in meters.
    wind_offset: Vec2,
    enabled: bool,
}

impl CloudSystem {
    pub(crate) fn new(
        device: &mut Device,
        pipelines: &mut Pipelines,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        let usage = TextureUsage::SAMPLED | TextureUsage::STORAGE;
        let noise = |device: &mut Device, name: &str, size: u32| {
            device.create_texture(&TextureDesc::new_3d(
                name,
                size,
                size,
                size,
                Format::Rgba8Unorm,
                usage,
            ))
        };
        let base_noise = noise(device, "cloud base noise", BASE_NOISE_SIZE)?;
        let detail_noise = noise(device, "cloud detail noise", DETAIL_NOISE_SIZE)?;
        let shadow_map = device.create_texture(&TextureDesc::new_2d(
            "cloud shadow map",
            SHADOW_MAP_SIZE,
            SHADOW_MAP_SIZE,
            Format::R16Float,
            usage,
        ))?;
        let environment = device.create_texture(&TextureDesc::new_2d(
            "cloud environment",
            ENVIRONMENT_SIZE.0,
            ENVIRONMENT_SIZE.1,
            Format::Rgba16Float,
            usage,
        ))?;
        let (width, height) = (width.div_ceil(2), height.div_ceil(2));
        let [march_color, march_distance, history_0, history_1] =
            Self::screen_textures(device, width, height)?;
        Ok(Self {
            base_noise,
            detail_noise,
            shadow_map,
            environment,
            march_color,
            march_distance,
            history: [history_0, history_1],
            width,
            height,
            noise_pipeline: pipelines.compute(device, "clouds/noise_gen.hlsl")?,
            shadow_pipeline: pipelines.compute(device, "clouds/shadow.hlsl")?,
            environment_pipeline: pipelines.compute(device, "clouds/environment.hlsl")?,
            march_pipeline: pipelines.compute(device, "clouds/march.hlsl")?,
            temporal_pipeline: pipelines.compute(device, "clouds/temporal.hlsl")?,
            noise_ready: false,
            environment_ready: false,
            has_history: false,
            parity: 0,
            wind_offset: Vec2::ZERO,
            enabled: false,
        })
    }

    fn screen_textures(
        device: &mut Device,
        width: u32,
        height: u32,
    ) -> Result<[Handle<Texture>; 4]> {
        let usage = TextureUsage::SAMPLED | TextureUsage::STORAGE;
        let mut texture = |name: &str, format| {
            device.create_texture(&TextureDesc::new_2d(name, width, height, format, usage))
        };
        Ok([
            texture("cloud march", Format::Rgba16Float)?,
            texture("cloud distance", Format::R16Float)?,
            texture("cloud history 0", Format::Rgba16Float)?,
            texture("cloud history 1", Format::Rgba16Float)?,
        ])
    }

    /// Recreates the screen-space textures for a new render size.
    pub(crate) fn resize(&mut self, device: &mut Device, width: u32, height: u32) -> Result<()> {
        for texture in [self.march_color, self.march_distance, self.history[0], self.history[1]] {
            device.destroy_texture(texture);
        }
        (self.width, self.height) = (width.div_ceil(2), height.div_ceil(2));
        let [march_color, march_distance, history_0, history_1] =
            Self::screen_textures(device, self.width, self.height)?;
        self.march_color = march_color;
        self.march_distance = march_distance;
        self.history = [history_0, history_1];
        self.has_history = false;
        Ok(())
    }

    /// Forces everything cached to be regenerated (after a shader reload).
    pub(crate) fn invalidate(&mut self) {
        self.noise_ready = false;
        self.environment_ready = false;
        self.has_history = false;
    }

    /// Advances the wind and returns this frame's cloud constants.
    pub(crate) fn begin_frame(
        &mut self,
        device: &Device,
        clouds: &Clouds,
        camera: Vec3,
        delta_time: f32,
    ) -> CloudConstants {
        self.enabled = clouds.coverage > 0.0 && clouds.top_altitude > clouds.base_altitude;
        self.wind_offset += clouds.wind * delta_time;
        // Snap the shadow map to whole texels so shadows do not shimmer as
        // the camera moves.
        let texel = SHADOW_MAP_EXTENT / SHADOW_MAP_SIZE as f32;
        let center = (camera.xz() / texel).round() * texel;
        // Roughly how much sun an average spot under this much cloud gets.
        let average_light = 1.0 - 0.65 * clouds.coverage.clamp(0.0, 1.0);
        CloudConstants {
            textures: [self.base_noise, self.detail_noise, self.shadow_map, self.environment]
                .map(|texture| device.texture_srv(texture)),
            layer: vec4(
                clouds.base_altitude,
                clouds.top_altitude,
                if self.enabled { clouds.coverage } else { 0.0 },
                clouds.density,
            ),
            wind: self.wind_offset.extend(0.0).extend(0.0),
            shadow: vec4(center.x, center.y, 1.0 / SHADOW_MAP_EXTENT, average_light),
        }
    }

    /// Renders what the rest of the frame looks up: the noise (once), the
    /// shadow map and the environment panorama. The frame constants must
    /// already be set.
    pub(crate) fn prepare(&mut self, device: &mut Device, pipelines: &Pipelines) -> Result<()> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Noise {
            output: u32,
            size: u32,
            detail: u32,
            _pad: u32,
        }
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Simple {
            output: u32,
            reset: u32,
            _pad: [u32; 2],
        }

        if !self.noise_ready {
            for (texture, size, detail) in
                [(self.base_noise, BASE_NOISE_SIZE, 0), (self.detail_noise, DETAIL_NOISE_SIZE, 1)]
            {
                device.write_textures(&[texture]);
                device.set_pass_constants(&Noise {
                    output: device.texture_uav(texture, 0),
                    size,
                    detail,
                    _pad: 0,
                })?;
                device.dispatch(pipelines.get(self.noise_pipeline), [size / 4; 3]);
                device.read_textures(&[texture]);
            }
            self.noise_ready = true;
        }
        // The shaders may sample these even when clouds are off.
        device.read_textures(&[self.shadow_map, self.environment]);
        if !self.enabled {
            self.environment_ready = false;
            self.has_history = false;
            return Ok(());
        }

        let scope = device.begin_scope("Cloud maps");
        device.write_textures(&[self.shadow_map]);
        device.set_pass_constants(&Simple {
            output: device.texture_uav(self.shadow_map, 0),
            reset: 0,
            _pad: [0; 2],
        })?;
        device.dispatch_2d(
            pipelines.get(self.shadow_pipeline),
            SHADOW_MAP_SIZE,
            SHADOW_MAP_SIZE,
            8,
        );
        device.read_textures(&[self.shadow_map]);

        device.write_textures(&[self.environment]);
        device.set_pass_constants(&Simple {
            output: device.texture_uav(self.environment, 0),
            reset: u32::from(!self.environment_ready),
            _pad: [0; 2],
        })?;
        device.dispatch_2d(
            pipelines.get(self.environment_pipeline),
            ENVIRONMENT_SIZE.0,
            ENVIRONMENT_SIZE.1,
            8,
        );
        device.read_textures(&[self.environment]);
        self.environment_ready = true;
        device.end_scope(scope);
        Ok(())
    }

    /// Ray-marches the clouds the camera sees, stopping at the surfaces in
    /// `depth` if given. Returns `None` when clouds are off.
    pub(crate) fn render(
        &mut self,
        device: &mut Device,
        pipelines: &Pipelines,
        depth: Option<Handle<Texture>>,
    ) -> Result<Option<CloudLayer>> {
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct March {
            depth: u32,
            out_color: u32,
            out_distance: u32,
            _pad: u32,
            size: [f32; 2],
            inv_size: [f32; 2],
        }
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct Temporal {
            color: u32,
            distance: u32,
            history: u32,
            out_color: u32,
            size: [f32; 2],
            inv_size: [f32; 2],
            has_history: u32,
            _pad: [u32; 3],
        }
        if !self.enabled {
            return Ok(None);
        }
        let scope = device.begin_scope("Clouds");
        let size = [self.width as f32, self.height as f32];
        let inv_size = [1.0 / size[0], 1.0 / size[1]];

        if let Some(depth) = depth {
            device.read_textures(&[depth]);
        }
        device.write_textures(&[self.march_color, self.march_distance]);
        device.set_pass_constants(&March {
            depth: depth.map_or(u32::MAX, |depth| device.texture_srv(depth)),
            out_color: device.texture_uav(self.march_color, 0),
            out_distance: device.texture_uav(self.march_distance, 0),
            _pad: 0,
            size,
            inv_size,
        })?;
        device.dispatch_2d(pipelines.get(self.march_pipeline), self.width, self.height, 8);

        let current = self.parity;
        let previous = current ^ 1;
        self.parity = previous;
        device.read_textures(&[self.march_color, self.march_distance, self.history[previous]]);
        device.write_textures(&[self.history[current]]);
        device.set_pass_constants(&Temporal {
            color: device.texture_srv(self.march_color),
            distance: device.texture_srv(self.march_distance),
            history: device.texture_srv(self.history[previous]),
            out_color: device.texture_uav(self.history[current], 0),
            size,
            inv_size,
            has_history: u32::from(self.has_history),
            _pad: [0; 3],
        })?;
        device.dispatch_2d(pipelines.get(self.temporal_pipeline), self.width, self.height, 8);
        device.read_textures(&[self.history[current]]);
        self.has_history = true;
        device.end_scope(scope);
        Ok(Some(CloudLayer { color: self.history[current], distance: self.march_distance }))
    }
}
