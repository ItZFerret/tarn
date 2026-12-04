//! Scene description: the plain data an application hands to the renderer.
//!
//! Everything here is CPU-side and has no GPU dependencies beyond pixel
//! formats: [`MeshData`] for geometry, [`ImageData`] for textures,
//! [`Material`] for surfaces and [`Camera`] for the viewpoint. The renderer
//! (`tarn_render`) uploads them and hands back small ids ([`MeshId`],
//! [`TextureId`], [`MaterialId`], [`InstanceId`]).
//!
//! Design: `docs/design/04-frame-pipeline.md`.
//!
//! ```
//! use tarn_core::math::*;
//! use tarn_scene::{Camera, Material, MeshData};
//!
//! let cube = MeshData::cuboid(Vec3::splat(0.5));
//! let red = Material { base_color: [0.8, 0.1, 0.1, 1.0], ..Material::default() };
//! let camera = Camera::looking_at(vec3(2.0, 1.5, 3.0), Vec3::ZERO);
//! # let _ = (cube, red, camera);
//! ```

mod camera;
mod climate;
mod effects;
mod environment;
mod landscape;
mod light;
mod mesh;

pub use camera::Camera;
pub use climate::{Calendar, Climate, Weather};
pub use effects::{
    Effects, Emitter, EmitterKind, LAVA_BURST_PERIOD, Lava, Waterfall, lava_burst_glow,
};
pub use environment::{
    Atmosphere, Clouds, Environment, Fog, Moon, NightSky, Ocean, Precipitation, Sun, Surfaces,
};
pub use landscape::{GROUND_KINDS, Ground, GroundLayer, GroundTextures, InlandWater, Landscape};
pub use light::{Light, Spot};
pub use mesh::{MeshData, Vertex};
use tarn_rhi::Format;

/// Identifies a mesh uploaded to the renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MeshId(pub u32);
/// Identifies a texture uploaded to the renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureId(pub u32);
/// Identifies a material registered with the renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MaterialId(pub u32);
/// Identifies an instance (a mesh placed in the world).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InstanceId(pub u32);

/// A texture as CPU data: a format and one byte buffer per mip level.
#[derive(Clone, Debug)]
pub struct ImageData {
    /// Width of mip level 0 in pixels.
    pub width: u32,
    /// Height of mip level 0 in pixels.
    pub height: u32,
    /// Pixel format. Use an `Srgb` format for color data (base color,
    /// emissive) and a linear one for everything else (normals, roughness).
    pub format: Format,
    /// Tightly packed pixel data, largest mip first. If only one level is
    /// given the renderer generates the rest.
    pub mips: Vec<Vec<u8>>,
}

impl ImageData {
    /// A single-level image.
    pub fn new(width: u32, height: u32, format: Format, pixels: Vec<u8>) -> Self {
        Self { width, height, format, mips: vec![pixels] }
    }

    /// A 1x1 image of one RGBA color.
    pub fn solid(color: [u8; 4], format: Format) -> Self {
        Self::new(1, 1, format, color.to_vec())
    }

    /// A two-color checkerboard with `cells` squares per side, useful as a
    /// test pattern.
    pub fn checker(size: u32, cells: u32, a: [u8; 4], b: [u8; 4]) -> Self {
        let mut pixels = Vec::with_capacity((size * size * 4) as usize);
        let cell = (size / cells.max(1)).max(1);
        for y in 0..size {
            for x in 0..size {
                pixels.extend(if (x / cell + y / cell).is_multiple_of(2) { a } else { b });
            }
        }
        Self::new(size, size, Format::Rgba8Srgb, pixels)
    }
}

/// A physically based surface description (the glTF metallic-roughness model).
///
/// Each factor is multiplied by the matching texture when one is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Base color (linear RGB) and opacity.
    pub base_color: [f32; 4],
    /// Emitted radiance (linear RGB).
    pub emissive: [f32; 3],
    /// Perceptual roughness: 0 is a mirror, 1 is fully rough.
    pub roughness: f32,
    /// 0 for dielectrics (rock, wood, water), 1 for metals.
    pub metallic: f32,
    /// Base color texture (sRGB).
    pub base_color_texture: Option<TextureId>,
    /// Tangent-space normal map.
    pub normal_texture: Option<TextureId>,
    /// Occlusion (R), roughness (G) and metallic (B) packed as in glTF.
    pub orm_texture: Option<TextureId>,
    /// Emissive texture (sRGB).
    pub emissive_texture: Option<TextureId>,
    /// Pixels whose opacity is below this are cut out. `None` means opaque.
    pub alpha_cutoff: Option<f32>,
    /// Render both sides (leaves, cloth). Back faces get a flipped normal.
    pub double_sided: bool,
    /// How many times the textures repeat across the mesh's UV range.
    pub uv_scale: f32,
    /// Whether this is a plant's foliage, and how it changes through the
    /// year: deciduous leaves turn golden in autumn and brown in winter,
    /// evergreen needles stay green.
    pub foliage: Foliage,
}

/// How a [`Material`] follows the seasons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Foliage {
    /// Not a plant (rock, wood, metal): only snow and rain change it.
    #[default]
    None,
    /// Leaves or needles that stay green all year (conifers).
    Evergreen,
    /// Leaves that turn in autumn and die back in winter (ferns, shrubs,
    /// broadleaf trees).
    Deciduous,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            base_color: [0.8, 0.8, 0.8, 1.0],
            emissive: [0.0; 3],
            roughness: 0.6,
            metallic: 0.0,
            base_color_texture: None,
            normal_texture: None,
            orm_texture: None,
            emissive_texture: None,
            alpha_cutoff: None,
            double_sided: false,
            uv_scale: 1.0,
            foliage: Foliage::None,
        }
    }
}

impl ImageData {
    /// Whether this image's format stores 8-bit RGBA, which is what
    /// [`generate_mips`](ImageData::generate_mips) supports.
    fn is_rgba8(&self) -> bool {
        matches!(self.format, Format::Rgba8Unorm | Format::Rgba8Srgb)
    }

    /// Builds the full mip chain from level 0 with a 2x2 box filter. sRGB
    /// images are averaged in linear light so that small mips do not darken.
    ///
    /// Does nothing if the image already has more than one level or is not
    /// 8-bit RGBA.
    pub fn generate_mips(&mut self) {
        if self.mips.len() != 1 || !self.is_rgba8() {
            return;
        }
        let srgb = self.format == Format::Rgba8Srgb;
        // Lookup tables between 8-bit sRGB and 16-bit linear values.
        let to_linear: Vec<u32> = (0..256)
            .map(|value| {
                let encoded = value as f32 / 255.0;
                let linear = if !srgb {
                    encoded
                } else if encoded <= 0.04045 {
                    encoded / 12.92
                } else {
                    ((encoded + 0.055) / 1.055).powf(2.4)
                };
                (linear * 65535.0 + 0.5) as u32
            })
            .collect();
        let to_encoded = |linear: u32| -> u8 {
            let linear = linear as f32 / 65535.0;
            let encoded = if !srgb {
                linear
            } else if linear <= 0.003_130_8 {
                linear * 12.92
            } else {
                1.055 * linear.powf(1.0 / 2.4) - 0.055
            };
            (encoded * 255.0 + 0.5) as u8
        };

        let (mut width, mut height) = (self.width as usize, self.height as usize);
        while width > 1 || height > 1 {
            let source = self.mips.last().expect("at least one mip level");
            let (next_width, next_height) = ((width / 2).max(1), (height / 2).max(1));
            let mut next = Vec::with_capacity(next_width * next_height * 4);
            for y in 0..next_height {
                let (y0, y1) = ((y * 2).min(height - 1), (y * 2 + 1).min(height - 1));
                for x in 0..next_width {
                    let (x0, x1) = ((x * 2).min(width - 1), (x * 2 + 1).min(width - 1));
                    for channel in 0..4 {
                        let texel = |x: usize, y: usize| source[(y * width + x) * 4 + channel];
                        let taps = [texel(x0, y0), texel(x1, y0), texel(x0, y1), texel(x1, y1)];
                        next.push(if channel == 3 {
                            // Alpha is always linear.
                            ((taps.iter().map(|&tap| u32::from(tap)).sum::<u32>() + 2) / 4) as u8
                        } else {
                            let sum: u32 = taps.iter().map(|&tap| to_linear[tap as usize]).sum();
                            to_encoded((sum + 2) / 4)
                        });
                    }
                }
            }
            self.mips.push(next);
            (width, height) = (next_width, next_height);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mip_chain_reaches_one_pixel_and_averages_in_linear_light() {
        let mut image = ImageData::checker(8, 8, [255, 255, 255, 255], [0, 0, 0, 255]);
        image.generate_mips();
        assert_eq!(image.mips.len(), 4);
        assert_eq!(image.mips[3].len(), 4);
        // Half white, half black averages to linear 0.5, which is sRGB 188.
        assert_eq!(image.mips[1][0], 188);
        assert_eq!(image.mips[3][3], 255);
    }
}
