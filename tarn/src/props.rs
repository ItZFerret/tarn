//! Props: models placed many times over a landscape (trees, rocks, ferns),
//! with the levels of detail that make thousands of them affordable.
//!
//! A scanned tree has half a million triangles. Drawing it at that detail is
//! right when it fills the screen and wasteful when it is a speck, so each
//! prop is uploaded at several levels of detail, which
//! [`Renderer::set_mesh_lods`] switches between by distance. The levels are
//! made here, from the model as loaded: foliage is thinned
//! ([`asset::thin_cards`](crate::asset::thin_cards)), solid parts are
//! simplified ([`asset::simplify`](crate::asset::simplify)), and the farthest
//! level can be an imposter: a few flat cards with pictures of the prop
//! ([`asset::bake_imposter`](crate::asset::bake_imposter)).
//!
//! ```no_run
//! use tarn::prelude::*;
//! use tarn::props;
//!
//! # fn main() -> tarn::Result<()> {
//! # let (mut device, mut renderer): (Device, Renderer) = unimplemented!();
//! let model = tarn::asset::load_gltf("assets/polyhaven/boulder_01/boulder_01_2k.gltf".as_ref())?;
//! let boulders = props::upload(&mut device, &mut renderer, &model, &props::ROCKS)?;
//! props::place(&mut renderer, &boulders[0], vec3(10.0, 0.0, -4.0), 0.3, 1.5);
//! # Ok(())
//! # }
//! ```

use std::time::Instant;

use tarn_asset::{IMPOSTER_ALPHA_CUTOFF, ImposterSource, Model, TextureKind, TextureOptions};
use tarn_core::Result;
use tarn_core::math::*;
use tarn_render::Renderer;
use tarn_rhi::Device;
use tarn_scene::*;
use tracing::info;

use crate::world::{MIB, texture_memory};

/// One level of detail of a prop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodLevel {
    /// Fraction of the foliage cards (twigs, leaves) kept at this level, from
    /// 1 (all) down; the survivors are enlarged to make up for the rest.
    /// Zero drops the foliage at this level and beyond.
    pub foliage: f32,
    /// How finely solid parts (trunks, rocks) are kept: the number of grid
    /// cells along the longest side that vertices are merged into. `Some(0)`
    /// keeps them as loaded, `None` drops them at this level and beyond.
    pub solid: Option<u32>,
    /// The level is drawn while the prop is nearer than this many meters
    /// (for a prop placed at scale one; larger copies keep it longer).
    /// Zero makes a level that is never drawn: one for rays only, see
    /// [`Detail::ray_level`].
    pub reach: f32,
}

/// How a kind of prop is drawn at every distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detail<'a> {
    /// The levels made from the model's own geometry, nearest first.
    pub levels: &'a [LodLevel],
    /// Which of `levels` shadows and reflections see. One of the coarser
    /// ones keeps ray tracing fast.
    pub ray_level: usize,
    /// Beyond the last of `levels`, draw the prop as an imposter (a few flat
    /// cards with pictures of it) out to this many meters. `None` stops
    /// drawing the prop where the levels end.
    pub imposter: Option<f32>,
    /// How the prop's leaves (its cutout materials) follow the seasons.
    pub foliage: Foliage,
}

/// Detail that suits conifers of a few meters.
pub const TREES: Detail<'static> = Detail {
    levels: &[
        LodLevel { foliage: 1.0, solid: Some(0), reach: 14.0 },
        LodLevel { foliage: 0.07, solid: Some(40), reach: 50.0 },
        // A sketch of the tree for shadows and reflections only: thinned
        // this far it looks threadbare, and the imposter looks better.
        LodLevel { foliage: 0.008, solid: Some(14), reach: 0.0 },
    ],
    ray_level: 2,
    imposter: Some(1000.0),
    foliage: Foliage::Evergreen,
};

/// Detail that suits rocks and other solid shapes of a meter or two.
pub const ROCKS: Detail<'static> = Detail {
    levels: &[
        LodLevel { foliage: 1.0, solid: Some(0), reach: 14.0 },
        LodLevel { foliage: 0.3, solid: Some(18), reach: 70.0 },
        LodLevel { foliage: 0.05, solid: Some(7), reach: 420.0 },
    ],
    ray_level: 1,
    imposter: None,
    foliage: Foliage::None,
};

/// Detail that suits undergrowth: ferns, tussocks, small plants.
pub const PLANTS: Detail<'static> = Detail {
    levels: &[
        LodLevel { foliage: 1.0, solid: Some(0), reach: 16.0 },
        LodLevel { foliage: 0.35, solid: Some(8), reach: 70.0 },
    ],
    ray_level: 1,
    imposter: None,
    foliage: Foliage::Deciduous,
};

/// The meshes that draw one part of a prop, each with the distance it is
/// drawn out to: what [`Renderer::set_mesh_lods`] takes.
type Levels = Vec<(MeshId, f32)>;

/// Width in pixels of each picture of an imposter.
const IMPOSTER_TILE: u32 = 256;

/// One uploaded prop: a variant of a model, ready to be placed.
#[derive(Clone, Debug)]
pub struct Prop {
    /// The name of the model object this came from.
    pub name: String,
    /// What to instance: one mesh and material per part (foliage, wood).
    pub parts: Vec<(MeshId, MaterialId)>,
    /// Size of the prop's bounding box in meters.
    pub size: Vec3,
    /// Height of the lowest point of the prop above its origin (usually a
    /// little below zero: models are made to sink into the ground).
    pub base: f32,
}

/// Uploads every object of `model` (a sheet of variants) as a prop with the
/// given detail. The textures stay 8-bit RGBA; [`upload_with`] can compress
/// them.
pub fn upload(
    device: &mut Device,
    renderer: &mut Renderer,
    model: &Model,
    detail: &Detail<'_>,
) -> Result<Vec<Prop>> {
    upload_with(device, renderer, model, detail, &TextureOptions::uncompressed())
}

/// [`upload`], with `options` saying whether the model's textures (and the
/// imposter's) are block-compressed and where compressed textures are
/// cached. Each image is compressed as what its materials use it for
/// ([`Model::image_kinds`]); `model` itself is left as it is, because
/// imposters are baked from its uncompressed images.
pub fn upload_with(
    device: &mut Device,
    renderer: &mut Renderer,
    model: &Model,
    detail: &Detail<'_>,
    options: &TextureOptions,
) -> Result<Vec<Prop>> {
    let started = Instant::now();
    let kinds = model.image_kinds();
    let images: Vec<(&ImageData, TextureKind)> =
        model.images.iter().zip(kinds).map(|(image, kind)| (&image.data, kind)).collect();
    let compressed = options.compressed_all(&images);
    let mut textures = Vec::with_capacity(model.images.len());
    let (mut memory, mut rgba8_memory) = (0, 0);
    for ((image, _), compressed) in images.iter().zip(&compressed) {
        let image = compressed.as_ref().unwrap_or(image);
        let (stored, rgba8) = texture_memory(image);
        (memory, rgba8_memory) = (memory + stored, rgba8_memory + rgba8);
        textures.push(renderer.add_texture(device, image)?);
    }
    info!(
        model = %model.name,
        images = images.len(),
        compressed = compressed.iter().flatten().count(),
        seconds = started.elapsed().as_secs_f32(),
        mib = (memory as f64 / MIB).round(),
        rgba8_mib = (rgba8_memory as f64 / MIB).round(),
        "prop textures ready"
    );
    let materials: Vec<MaterialId> = model
        .materials
        .iter()
        .map(|material| {
            let foliage = if material.is_cutout() { detail.foliage } else { Foliage::None };
            renderer.add_material(Material { foliage, ..material.to_material(&textures) })
        })
        .collect();
    device.flush()?;

    let mut props = Vec::with_capacity(model.objects.len());
    for (index, object) in model.objects.iter().enumerate() {
        // One part per foliage material; all solid geometry that shares its
        // textures with the first solid material is merged into one part.
        let mut parts: Vec<(usize, MeshData)> = Vec::new();
        for merged in model.merged_object(index) {
            let material = &model.materials[merged.material];
            let like = parts.iter_mut().find(|(other, _)| {
                let other = &model.materials[*other];
                !material.is_cutout()
                    && !other.is_cutout()
                    && other.base_color_texture == material.base_color_texture
            });
            match like {
                Some((_, mesh)) => append(mesh, &merged.mesh),
                None => parts.push((merged.material, merged.mesh)),
            }
        }
        let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for (_, mesh) in &parts {
            let (low, high) = mesh.bounds();
            (min, max) = (min.min(low), max.max(high));
        }

        // The levels of each part: the mesh instances are made of, and what
        // is drawn out to which distance.
        let mut uploaded: Vec<(MeshId, MaterialId, Levels)> = Vec::new();
        for (material, mesh) in &parts {
            let cutout = model.materials[*material].is_cutout();
            // Make each level until one comes out empty or is dropped.
            let mut meshes: Vec<(MeshData, f32)> = Vec::new();
            for level in detail.levels {
                let made = if cutout {
                    (level.foliage > 0.0)
                        .then(|| tarn_asset::thin_cards(mesh, level.foliage, index as u32))
                } else {
                    level.solid.map(|cells| match cells {
                        0 => mesh.clone(),
                        cells => tarn_asset::simplify(mesh, cells),
                    })
                };
                match made {
                    Some(made) if !made.indices.is_empty() => meshes.push((made, level.reach)),
                    _ => break,
                }
            }
            if meshes.is_empty() {
                continue;
            }
            let ray = detail.ray_level.min(meshes.len() - 1);
            let mut lods = Vec::with_capacity(meshes.len());
            let mut seen_by_rays = None;
            for (level, (mesh, reach)) in meshes.iter().enumerate() {
                let id = if level == ray {
                    *seen_by_rays.insert(renderer.add_mesh(device, mesh)?)
                } else if *reach > 0.0 {
                    renderer.add_lod_mesh(device, mesh)?
                } else {
                    continue;
                };
                if *reach > 0.0 {
                    lods.push((id, *reach));
                }
            }
            let seen_by_rays = seen_by_rays.expect("the ray level is one of the levels made");
            uploaded.push((seen_by_rays, materials[*material], lods));
            device.flush()?;
        }

        // The imposter pictures the whole prop, so it takes over from the
        // part that is drawn farthest, where all the others have ended.
        let reach = |lods: &[(MeshId, f32)]| lods.last().map_or(0.0, |level| level.1);
        let farthest = uploaded.iter_mut().max_by(|a, b| reach(&a.2).total_cmp(&reach(&b.2)));
        if let (Some(reach), Some((_, _, lods))) = (detail.imposter, farthest) {
            let sources: Vec<ImposterSource<'_>> = parts
                .iter()
                .map(|(material, mesh)| {
                    let material = &model.materials[*material];
                    ImposterSource {
                        mesh,
                        base_color: material.base_color,
                        texture: material.base_color_texture.map(|image| &model.images[image].data),
                        alpha_cutoff: material.alpha_cutoff,
                        uv_scale: material.uv_scale,
                    }
                })
                .collect();
            if let Some(imposter) = tarn_asset::bake_imposter(&sources, IMPOSTER_TILE) {
                let base_color = options.compressed(&imposter.base_color, TextureKind::Color);
                let base_color = base_color.as_ref().unwrap_or(&imposter.base_color);
                let base_color = renderer.add_texture(device, base_color)?;
                let normal = options.compressed(&imposter.normal, TextureKind::Normal);
                let normal =
                    renderer.add_texture(device, normal.as_ref().unwrap_or(&imposter.normal))?;
                let material = renderer.add_material(Material {
                    base_color_texture: Some(base_color),
                    normal_texture: Some(normal),
                    roughness: 0.8,
                    alpha_cutoff: Some(IMPOSTER_ALPHA_CUTOFF),
                    base_color: [1.0; 4],
                    foliage: detail.foliage,
                    ..Material::default()
                });
                let mesh = renderer.add_lod_mesh(device, &imposter.mesh)?;
                renderer.set_mesh_material(mesh, material);
                lods.push((mesh, reach));
                device.flush()?;
            }
        }
        for (mesh, _, lods) in &uploaded {
            renderer.set_mesh_lods(*mesh, lods);
        }
        props.push(Prop {
            name: object.name.clone(),
            parts: uploaded.into_iter().map(|(mesh, material, _)| (mesh, material)).collect(),
            size: max - min,
            base: min.y,
        });
    }
    Ok(props)
}

/// Appends `other` to `mesh`.
fn append(mesh: &mut MeshData, other: &MeshData) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices.extend_from_slice(&other.vertices);
    mesh.indices.extend(other.indices.iter().map(|index| index + base));
}

/// Places a prop upright at `position`, turned by `yaw` radians about the
/// vertical and scaled uniformly. Returns one instance per part.
pub fn place(
    renderer: &mut Renderer,
    prop: &Prop,
    position: Vec3,
    yaw: f32,
    scale: f32,
) -> Vec<InstanceId> {
    let world = Mat4::from_scale_rotation_translation(
        Vec3::splat(scale),
        Quat::from_rotation_y(yaw),
        position,
    );
    place_with(renderer, prop, world)
}

/// Places a prop with an arbitrary transform (translation, rotation and
/// uniform scale). Returns one instance per part.
pub fn place_with(renderer: &mut Renderer, prop: &Prop, world: Mat4) -> Vec<InstanceId> {
    prop.parts
        .iter()
        .map(|&(mesh, material)| renderer.add_instance(mesh, material, world))
        .collect()
}
