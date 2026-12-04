//! The textures a frame renders into.

use bytemuck::{Pod, Zeroable};
use tarn_core::{Handle, Result};
use tarn_rhi::*;

/// The three lighting signals the hybrid integrator produces and the denoiser
/// cleans up.
#[derive(Clone, Copy)]
pub(crate) struct Signals {
    /// How much of the sun each pixel sees (0..1).
    pub(crate) visibility: Handle<Texture>,
    /// Indirect diffuse radiance; alpha is hit distance or history length.
    pub(crate) diffuse: Handle<Texture>,
    /// Indirect specular radiance; alpha is hit distance.
    pub(crate) specular: Handle<Texture>,
}

impl Signals {
    fn new(device: &mut Device, name: &str, width: u32, height: u32) -> Result<Self> {
        let usage = TextureUsage::STORAGE | TextureUsage::SAMPLED;
        let mut texture = |suffix: &str, format| {
            let name = format!("{name} {suffix}");
            device.create_texture(&TextureDesc::new_2d(&name, width, height, format, usage))
        };
        Ok(Self {
            visibility: texture("visibility", Format::R16Float)?,
            diffuse: texture("diffuse", Format::Rgba16Float)?,
            specular: texture("specular", Format::Rgba16Float)?,
        })
    }

    pub(crate) fn all(&self) -> [Handle<Texture>; 3] {
        [self.visibility, self.diffuse, self.specular]
    }
}

/// Textures that only the AMD FSR Ray Regeneration denoiser reads.
#[derive(Clone, Copy)]
pub(crate) struct RayRegenerationInputs {
    /// View-space z (negative in front of the camera).
    pub(crate) linear_depth: Handle<Texture>,
    /// What the denoised diffuse light is multiplied by, square-rooted.
    pub(crate) diffuse_albedo: Handle<Texture>,
    /// What the denoised specular light is multiplied by, square-rooted.
    pub(crate) specular_albedo: Handle<Texture>,
    /// The G-buffer's normal, roughness and material type, in a format the
    /// SDK knows.
    pub(crate) normals: Handle<Texture>,
}

impl RayRegenerationInputs {
    fn new(device: &mut Device, width: u32, height: u32) -> Result<Self> {
        let usage = TextureUsage::STORAGE | TextureUsage::SAMPLED;
        let mut texture = |name: &str, format| {
            device.create_texture(&TextureDesc::new_2d(name, width, height, format, usage))
        };
        Ok(Self {
            linear_depth: texture("ray regeneration linear depth", Format::R32Float)?,
            diffuse_albedo: texture("ray regeneration diffuse albedo", Format::Rgba8Unorm)?,
            specular_albedo: texture("ray regeneration specular albedo", Format::Rgba8Unorm)?,
            normals: texture("ray regeneration normals", Format::R10G10B10A2Unorm)?,
        })
    }

    pub(crate) fn all(&self) -> [Handle<Texture>; 4] {
        [self.linear_depth, self.diffuse_albedo, self.specular_albedo, self.normals]
    }
}

/// Mirrors `GBufferIndices` in `shaders/geometry/gbuffer_output.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GBufferIndices {
    depth: u32,
    diffuse_albedo: u32,
    specular_albedo: u32,
    normal_roughness: u32,
    motion: u32,
    emissive: u32,
    _pad: [u32; 2],
}

/// Every render target, at render resolution unless noted.
pub(crate) struct Targets {
    pub(crate) width: u32,
    pub(crate) height: u32,

    pub(crate) depth: Handle<Texture>,
    pub(crate) diffuse_albedo: Handle<Texture>,
    pub(crate) specular_albedo: Handle<Texture>,
    pub(crate) normal_roughness: Handle<Texture>,
    pub(crate) motion: Handle<Texture>,
    pub(crate) emissive: Handle<Texture>,

    /// This frame's raw one-sample-per-pixel lighting.
    pub(crate) noisy: Signals,
    /// Temporally accumulated lighting; index `frame & 1` is this frame's.
    pub(crate) history: [Signals; 2],
    /// View depth per pixel, kept for a frame to validate history.
    pub(crate) view_depth: [Handle<Texture>; 2],
    /// Last frame's normals, for the same purpose.
    pub(crate) prev_normal: Handle<Texture>,
    /// Scratch pair for the spatial filter; `filter[0]` holds the final
    /// denoised lighting after the last pass (and until next frame's filter).
    pub(crate) filter: [Signals; 2],
    /// Inputs to AMD FSR Ray Regeneration that the G-buffer does not hold
    /// in the form it wants; see `shaders/denoise/ray_regeneration_inputs.hlsl`.
    pub(crate) ray_regeneration: RayRegenerationInputs,

    /// Lit scene radiance, multiplied by the exposure.
    pub(crate) scene_color: Handle<Texture>,
    /// Copies of the scene color and depth from before water was drawn,
    /// for the water to look through.
    pub(crate) opaque_color: Handle<Texture>,
    pub(crate) opaque_depth: Handle<Texture>,
    /// The reference path tracer's running average.
    pub(crate) accumulation: Handle<Texture>,
}

impl Targets {
    pub(crate) const GBUFFER_FORMATS: [Format; 5] = [
        Format::Rgba8Srgb,
        Format::Rgba8Srgb,
        Format::Rgba16Unorm,
        Format::Rgba16Float,
        Format::R11G11B10Float,
    ];

    pub(crate) fn new(device: &mut Device, width: u32, height: u32) -> Result<Self> {
        let attachment = TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED;
        let compute = TextureUsage::STORAGE | TextureUsage::SAMPLED;
        let mut texture = |name: &str, format, usage| {
            device.create_texture(&TextureDesc::new_2d(name, width, height, format, usage))
        };
        let [diffuse, specular, normal, motion, emissive] = Self::GBUFFER_FORMATS;
        let depth =
            texture("depth", Format::D32Float, TextureUsage::DEPTH | TextureUsage::SAMPLED)?;
        let diffuse_albedo = texture("diffuse albedo", diffuse, attachment)?;
        let specular_albedo = texture("specular albedo", specular, attachment)?;
        let normal_roughness = texture("normal roughness", normal, attachment)?;
        let motion = texture("motion", motion, attachment)?;
        let emissive = texture("emissive", emissive, attachment)?;
        let view_depth = [
            texture("view depth 0", Format::R32Float, compute)?,
            texture("view depth 1", Format::R32Float, compute)?,
        ];
        let prev_normal = texture("previous normal", normal, TextureUsage::SAMPLED)?;
        let scene_color =
            texture("scene color", Format::Rgba16Float, compute | TextureUsage::RENDER_TARGET)?;
        let opaque_color = texture("opaque color", Format::Rgba16Float, TextureUsage::SAMPLED)?;
        let opaque_depth =
            texture("opaque depth", Format::D32Float, TextureUsage::DEPTH | TextureUsage::SAMPLED)?;
        let accumulation = texture("reference accumulation", Format::Rgba32Float, compute)?;
        Ok(Self {
            width,
            height,
            depth,
            diffuse_albedo,
            specular_albedo,
            normal_roughness,
            motion,
            emissive,
            noisy: Signals::new(device, "noisy", width, height)?,
            history: [
                Signals::new(device, "history 0", width, height)?,
                Signals::new(device, "history 1", width, height)?,
            ],
            view_depth,
            prev_normal,
            filter: [
                Signals::new(device, "filter 0", width, height)?,
                Signals::new(device, "filter 1", width, height)?,
            ],
            ray_regeneration: RayRegenerationInputs::new(device, width, height)?,
            scene_color,
            opaque_color,
            opaque_depth,
            accumulation,
        })
    }

    /// The G-buffer color targets, in the order the shaders output them.
    pub(crate) fn gbuffer(&self) -> [Handle<Texture>; 5] {
        [
            self.diffuse_albedo,
            self.specular_albedo,
            self.normal_roughness,
            self.motion,
            self.emissive,
        ]
    }

    /// The G-buffer as bindless indices, for lighting shaders.
    pub(crate) fn gbuffer_indices(&self, device: &Device) -> GBufferIndices {
        GBufferIndices {
            depth: device.texture_srv(self.depth),
            diffuse_albedo: device.texture_srv(self.diffuse_albedo),
            specular_albedo: device.texture_srv(self.specular_albedo),
            normal_roughness: device.texture_srv(self.normal_roughness),
            motion: device.texture_srv(self.motion),
            emissive: device.texture_srv(self.emissive),
            _pad: [0; 2],
        }
    }

    /// Makes the whole G-buffer readable by shaders.
    pub(crate) fn read_gbuffer(&self, device: &mut Device) {
        device.read_textures(&self.gbuffer());
        device.read_textures(&[self.depth]);
    }

    pub(crate) fn destroy(&self, device: &mut Device) {
        let signals =
            [self.noisy, self.history[0], self.history[1], self.filter[0], self.filter[1]];
        let textures = self
            .gbuffer()
            .into_iter()
            .chain([self.depth, self.prev_normal, self.scene_color, self.accumulation])
            .chain([self.opaque_color, self.opaque_depth])
            .chain(self.view_depth)
            .chain(self.ray_regeneration.all())
            .chain(signals.iter().flat_map(Signals::all));
        for texture in textures {
            device.destroy_texture(texture);
        }
    }
}
