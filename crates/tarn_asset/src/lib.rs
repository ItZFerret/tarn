//! Asset import: turns files on disk into the CPU-side data of [`tarn_scene`].
//!
//! | Function | What it loads |
//! | --- | --- |
//! | [`load_gltf`] | A glTF 2.0 model (`.gltf` with external files, or `.glb`) as a [`Model`] |
//! | [`load_image`] | One PNG, JPEG, OpenEXR or Radiance HDR file as an RGBA8 [`ImageData`] |
//! | [`pack_orm`] | Separate occlusion / roughness / metallic maps as one packed ORM texture |
//! | [`apply_alpha`] | A separate opacity map into the alpha channel of a color texture |
//! | [`block_compress`] | An RGBA8 texture with its mip chain into BC7 or BC5 |
//! | [`TextureOptions`] | Whether loaders compress textures, through a [`TextureCache`] on disk |
//!
//! Everything here is plain CPU work with no GPU dependency. The results are
//! handed to the renderer, which uploads them and returns ids.
//!
//! Design: `docs/design/01-architecture.md` and `docs/design/04-frame-pipeline.md`.
//!
//! # Example
//!
//! ```no_run
//! use std::path::Path;
//!
//! # fn main() -> tarn_core::Result<()> {
//! let model = tarn_asset::load_gltf(Path::new("assets/polyhaven/boulder_01/boulder_01_2k.gltf"))?;
//! let (min, max) = model.bounds;
//! println!("{}: {} triangles, {} m tall", model.name, model.triangle_count(), max.y - min.y);
//!
//! // One mesh per material, with the node transforms baked in: the cheapest
//! // thing to draw.
//! for merged in model.merged() {
//!     let material = &model.materials[merged.material];
//!     println!("{}: {} triangles", material.name, merged.mesh.triangle_count());
//! }
//!
//! // A tiling ground material from separate files.
//! let albedo = tarn_asset::load_image(Path::new("grass_diff_2k.jpg"), true)?;
//! let normal = tarn_asset::load_image(Path::new("grass_nor_gl_2k.jpg"), false)?;
//! # let _ = (albedo, normal);
//! # Ok(())
//! # }
//! ```
//!
//! # Conventions
//!
//! The loaders produce what [`tarn_scene`] documents, which is also what glTF
//! uses, so nothing is converted on the way in:
//!
//! - Right-handed, Y up, meters. Triangles are counter-clockwise seen from
//!   their front.
//! - Tangents follow glTF: the bitangent is `cross(normal, tangent) * tangent.w`.
//!   Normal maps are OpenGL style (+Y up; Poly Haven's `nor_gl`).
//! - Base color and emissive images are [`Format::Rgba8Srgb`]; normal and ORM
//!   images are [`Format::Rgba8Unorm`].
//! - ORM images hold occlusion in R, roughness in G and metallic in B.
//!
//! [`ImageData`]: tarn_scene::ImageData
//! [`Format::Rgba8Srgb`]: tarn_rhi::Format::Rgba8Srgb
//! [`Format::Rgba8Unorm`]: tarn_rhi::Format::Rgba8Unorm

mod accessor;
mod compress;
mod gltf_import;
mod imposter;
mod lod;
mod model;
#[cfg(test)]
mod test_util;
mod texture;
mod texture_cache;
mod uri;

use std::fmt::Display;
use std::path::Path;

pub use compress::{TextureKind, block_compress};
pub use gltf_import::load_gltf;
pub use imposter::{IMPOSTER_ALPHA_CUTOFF, Imposter, ImposterSource, bake_imposter};
pub use lod::{simplify, thin_cards};
pub use model::{MergedMesh, Model, ModelImage, ModelMaterial, ModelObject, ModelPart};
use tarn_core::Error;
pub use texture::{apply_alpha, load_image, pack_orm, preserve_alpha_coverage};
pub use texture_cache::{CacheKey, TextureCache, TextureOptions};

/// An [`Error::Asset`] that names the file it is about.
pub(crate) fn asset_error(path: &Path, message: impl Display) -> Error {
    Error::Asset(format!("{}: {message}", path.display()))
}
