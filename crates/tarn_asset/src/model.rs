//! The result of loading a model file: [`Model`] and its pieces.

use glam::{Mat3, Mat4, Vec3};
use tarn_rhi::Format;
use tarn_scene::{ImageData, Material, MeshData, TextureId};

use crate::TextureKind;

/// A model loaded from a file: geometry, materials and decoded textures.
///
/// The pieces refer to each other by index: a [`ModelPart`] names its entry in
/// [`materials`](Model::materials) and in [`objects`](Model::objects), and a
/// [`ModelMaterial`] names its entries in [`images`](Model::images).
///
/// Many asset files are "sheets" holding several variants of one thing side by
/// side (three saplings, six rocks). Each variant is one of the
/// [`objects`](Model::objects); [`merged_object`](Model::merged_object) returns
/// one of them on its own, moved to the origin.
#[derive(Clone, Debug)]
pub struct Model {
    /// The file name without its extension.
    pub name: String,
    /// Decoded textures as 8-bit RGBA. Each source image appears once per color
    /// space it is used in.
    pub images: Vec<ModelImage>,
    /// The materials, in file order. If any geometry has no material, a default
    /// one is appended for it.
    pub materials: Vec<ModelMaterial>,
    /// The top-level objects (root nodes that contain geometry), in file order.
    pub objects: Vec<ModelObject>,
    /// The geometry: one part per mesh primitive per node that uses it.
    pub parts: Vec<ModelPart>,
    /// World-space bounding box over all parts as `(min, max)`. Both are zero
    /// for a model without geometry.
    pub bounds: (Vec3, Vec3),
}

/// One decoded texture of a [`Model`].
#[derive(Clone, Debug)]
pub struct ModelImage {
    /// The name of the file the image was read from, such as
    /// `fern_02_diff_2k.jpg`, or for an embedded image its name in the glTF file.
    /// A texture packed by the loader ends in ` (ORM)`.
    pub name: String,
    /// The pixels. The format says whether they are sRGB or linear.
    pub data: ImageData,
}

/// A surface description: [`tarn_scene::Material`] with textures given as
/// indices into [`Model::images`] instead of renderer ids.
///
/// Turn it into a renderer material with [`to_material`](Self::to_material)
/// once the images are uploaded.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelMaterial {
    /// The material's name in the file. Poly Haven names say what the surface
    /// is, for example `fir_sapling_twigs` or `island_tree_01_leaves`.
    pub name: String,
    /// Base color (linear RGB) and opacity.
    pub base_color: [f32; 4],
    /// Emitted radiance (linear RGB).
    pub emissive: [f32; 3],
    /// Perceptual roughness: 0 is a mirror, 1 is fully rough.
    pub roughness: f32,
    /// 0 for dielectrics, 1 for metals.
    pub metallic: f32,
    /// Base color texture (sRGB), with opacity in alpha.
    pub base_color_texture: Option<usize>,
    /// Tangent-space normal map (linear, OpenGL convention).
    pub normal_texture: Option<usize>,
    /// Occlusion (R), roughness (G) and metallic (B) texture (linear).
    pub orm_texture: Option<usize>,
    /// Emissive texture (sRGB).
    pub emissive_texture: Option<usize>,
    /// Pixels whose opacity is below this are cut out. `None` means opaque.
    pub alpha_cutoff: Option<f32>,
    /// Render both sides (leaves, cloth).
    pub double_sided: bool,
    /// How many times the textures repeat across the mesh's UV range.
    pub uv_scale: f32,
}

impl Default for ModelMaterial {
    /// The same neutral gray dielectric as [`Material::default`].
    fn default() -> Self {
        let material = Material::default();
        Self {
            name: "default".to_owned(),
            base_color: material.base_color,
            emissive: material.emissive,
            roughness: material.roughness,
            metallic: material.metallic,
            base_color_texture: None,
            normal_texture: None,
            orm_texture: None,
            emissive_texture: None,
            alpha_cutoff: material.alpha_cutoff,
            double_sided: material.double_sided,
            uv_scale: material.uv_scale,
        }
    }
}

impl ModelMaterial {
    /// The renderer material, given the renderer's id for every image of the
    /// model: `textures[i]` is the uploaded [`Model::images`]`[i]`.
    ///
    /// A texture whose index is not in `textures` is left unset.
    pub fn to_material(&self, textures: &[TextureId]) -> Material {
        let texture = |index: Option<usize>| index.and_then(|index| textures.get(index).copied());
        Material {
            base_color: self.base_color,
            emissive: self.emissive,
            roughness: self.roughness,
            metallic: self.metallic,
            base_color_texture: texture(self.base_color_texture),
            normal_texture: texture(self.normal_texture),
            orm_texture: texture(self.orm_texture),
            emissive_texture: texture(self.emissive_texture),
            alpha_cutoff: self.alpha_cutoff,
            double_sided: self.double_sided,
            uv_scale: self.uv_scale,
            foliage: tarn_scene::Foliage::None,
        }
    }

    /// Whether the material cuts holes with its opacity (foliage cards).
    pub fn is_cutout(&self) -> bool {
        self.alpha_cutoff.is_some()
    }
}

/// A top-level object of a [`Model`]: a root node of the file and everything
/// below it.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelObject {
    /// The root node's name, for example `fir_sapling_medium_b_LOD0`.
    pub name: String,
    /// The root node's transform: where the object sits in the file's layout.
    pub transform: Mat4,
}

/// One piece of geometry with a single material.
#[derive(Clone, Debug)]
pub struct ModelPart {
    /// The name of the node that places this geometry.
    pub name: String,
    /// Index into [`Model::objects`] of the top-level object this belongs to.
    pub object: usize,
    /// The geometry, in the part's local space.
    pub mesh: MeshData,
    /// Index into [`Model::materials`].
    pub material: usize,
    /// Local-to-world transform (the node's transform including its parents').
    /// Its determinant is never negative: a mirroring transform is stored with
    /// the mirror applied to the vertices instead, so that triangles stay
    /// counter-clockwise.
    pub transform: Mat4,
}

/// All geometry of one material, produced by [`Model::merged`] and
/// [`Model::merged_object`].
#[derive(Clone, Debug)]
pub struct MergedMesh {
    /// Index into [`Model::materials`].
    pub material: usize,
    /// The combined geometry, with all node transforms applied.
    pub mesh: MeshData,
}

impl Model {
    /// Total number of triangles in all parts.
    pub fn triangle_count(&self) -> usize {
        self.parts.iter().map(|part| part.mesh.triangle_count()).sum()
    }

    /// What each of [`images`](Model::images) holds, judged by how the
    /// materials use it, for [`block_compress`](crate::block_compress).
    ///
    /// An image is a [`TextureKind::Normal`] only if every material that uses
    /// it uses it as a normal map, because the compressed form drops the blue
    /// channel. Otherwise sRGB images are [`TextureKind::Color`] and linear
    /// ones [`TextureKind::Data`].
    pub fn image_kinds(&self) -> Vec<TextureKind> {
        let mut normal = vec![None; self.images.len()];
        for material in &self.materials {
            let uses = [
                (material.normal_texture, true),
                (material.base_color_texture, false),
                (material.orm_texture, false),
                (material.emissive_texture, false),
            ];
            for (index, as_normal) in uses {
                if let Some(slot) = index.and_then(|index| normal.get_mut(index)) {
                    *slot = Some(slot.unwrap_or(true) && as_normal);
                }
            }
        }
        self.images
            .iter()
            .zip(normal)
            .map(|(image, normal)| match normal {
                Some(true) => TextureKind::Normal,
                _ if image.data.format == Format::Rgba8Srgb => TextureKind::Color,
                _ => TextureKind::Data,
            })
            .collect()
    }

    /// Bakes the transforms into the vertices and joins all parts that share a
    /// material, giving one mesh per material in use (ordered by material
    /// index). The meshes are in world space, so they are drawn with an
    /// identity transform.
    ///
    /// This is the cheapest form to render: fewer draws and fewer ray-tracing
    /// acceleration structures.
    pub fn merged(&self) -> Vec<MergedMesh> {
        self.merge(self.parts.iter().map(|part| (part, part.transform)))
    }

    /// Like [`merged`](Self::merged), but only for the top-level object
    /// `object` (an index into [`objects`](Model::objects)), and moved so that
    /// the object's own origin is at the world origin: the root node's
    /// translation is removed, its rotation and scale are kept.
    ///
    /// Use this to pull one variant out of a sheet of variants. Returns nothing
    /// if `object` is out of range.
    pub fn merged_object(&self, object: usize) -> Vec<MergedMesh> {
        let Some(root) = self.objects.get(object) else {
            return Vec::new();
        };
        let to_origin = Mat4::from_translation(-root.transform.w_axis.truncate());
        self.merge(
            self.parts
                .iter()
                .filter(|part| part.object == object)
                .map(|part| (part, to_origin * part.transform)),
        )
    }

    /// Joins `parts`, each with the transform to bake, by material.
    fn merge<'a>(&self, parts: impl Iterator<Item = (&'a ModelPart, Mat4)>) -> Vec<MergedMesh> {
        let mut merged: Vec<MergedMesh> = Vec::new();
        for (part, transform) in parts {
            let slot = match merged.binary_search_by_key(&part.material, |entry| entry.material) {
                Ok(slot) => slot,
                Err(slot) => {
                    let entry = MergedMesh { material: part.material, mesh: MeshData::default() };
                    merged.insert(slot, entry);
                    slot
                }
            };
            append_transformed(&mut merged[slot].mesh, &part.mesh, transform);
        }
        merged
    }
}

/// Appends `source`, transformed by `transform`, to `target`.
fn append_transformed(target: &mut MeshData, source: &MeshData, transform: Mat4) {
    let linear = Mat3::from_mat4(transform);
    let mirrored = linear.determinant() < 0.0;
    // Normals transform by the inverse transpose so that they stay perpendicular
    // to the surface under non-uniform scale.
    let normal_matrix =
        if linear.determinant() == 0.0 { linear } else { linear.inverse().transpose() };
    let base = target.vertices.len() as u32;

    target.vertices.extend(source.vertices.iter().map(|vertex| {
        let mut vertex = *vertex;
        vertex.position = transform.transform_point3(Vec3::from(vertex.position)).to_array();
        let normal = normal_matrix * Vec3::from(vertex.normal);
        vertex.normal = normal.try_normalize().unwrap_or(Vec3::Y).to_array();
        let [x, y, z, sign] = vertex.tangent;
        let tangent = (linear * Vec3::new(x, y, z)).try_normalize().unwrap_or(Vec3::X);
        // A mirror flips the handedness of the tangent frame.
        vertex.tangent = tangent.extend(if mirrored { -sign } else { sign }).to_array();
        vertex
    }));
    target.indices.extend(source.indices.as_chunks::<3>().0.iter().flat_map(|&[a, b, c]| {
        // A mirror also turns triangles inside out; swap two corners to undo it.
        if mirrored { [base + a, base + c, base + b] } else { [base + a, base + b, base + c] }
    }));
}

/// The bounding box of `parts` in world space as `(min, max)`.
pub(crate) fn world_bounds(parts: &[ModelPart]) -> (Vec3, Vec3) {
    let mut points = parts.iter().flat_map(|part| {
        part.mesh
            .vertices
            .iter()
            .map(|vertex| part.transform.transform_point3(Vec3::from(vertex.position)))
    });
    let Some(first) = points.next() else {
        return (Vec3::ZERO, Vec3::ZERO);
    };
    points.fold((first, first), |(min, max), point| (min.min(point), max.max(point)))
}

#[cfg(test)]
mod tests {
    use tarn_scene::Vertex;

    use super::*;

    /// A one-triangle part in the XY plane facing +Z.
    fn triangle_part(material: usize, object: usize, transform: Mat4) -> ModelPart {
        let vertex = |x: f32, y: f32| Vertex {
            position: [x, y, 0.0],
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv: [x, y],
        };
        ModelPart {
            name: "triangle".to_owned(),
            object,
            mesh: MeshData {
                vertices: vec![vertex(0.0, 0.0), vertex(1.0, 0.0), vertex(0.0, 1.0)],
                indices: vec![0, 1, 2],
            },
            material,
            transform,
        }
    }

    fn model(parts: Vec<ModelPart>, objects: Vec<ModelObject>) -> Model {
        let bounds = world_bounds(&parts);
        Model {
            name: "test".to_owned(),
            images: Vec::new(),
            materials: vec![ModelMaterial::default(); 2],
            objects,
            parts,
            bounds,
        }
    }

    fn object(name: &str, transform: Mat4) -> ModelObject {
        ModelObject { name: name.to_owned(), transform }
    }

    /// The geometric normal of a mesh's first triangle.
    fn face_normal(mesh: &MeshData) -> Vec3 {
        let [a, b, c] =
            [0, 1, 2].map(|i| Vec3::from(mesh.vertices[mesh.indices[i] as usize].position));
        (b - a).cross(c - a).normalize()
    }

    #[test]
    fn merged_joins_parts_by_material_and_bakes_transforms() {
        let shift = Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0));
        let model = model(
            vec![
                triangle_part(1, 0, Mat4::IDENTITY),
                triangle_part(0, 0, Mat4::IDENTITY),
                triangle_part(1, 0, shift),
            ],
            vec![object("root", Mat4::IDENTITY)],
        );
        assert_eq!(model.triangle_count(), 3);
        assert_eq!(model.bounds, (Vec3::ZERO, Vec3::new(11.0, 1.0, 0.0)));

        let merged = model.merged();
        assert_eq!(merged.iter().map(|entry| entry.material).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(merged[0].mesh.triangle_count(), 1);
        let joined = &merged[1].mesh;
        assert_eq!(joined.indices, [0, 1, 2, 3, 4, 5]);
        assert_eq!(joined.vertices[4].position, [11.0, 0.0, 0.0]);
        assert_eq!(joined.vertices[4].normal, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn merged_rotates_normals_and_tangents() {
        // A quarter turn about Y takes +Z to +X and +X to -Z.
        let turn = Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let model = model(vec![triangle_part(0, 0, turn)], vec![object("root", turn)]);
        let mesh = &model.merged()[0].mesh;
        assert!(Vec3::from(mesh.vertices[0].normal).distance(Vec3::X) < 1e-6);
        let [x, y, z, sign] = mesh.vertices[0].tangent;
        assert!(Vec3::new(x, y, z).distance(Vec3::NEG_Z) < 1e-6);
        assert_eq!(sign, 1.0);
        assert!(face_normal(mesh).distance(Vec3::X) < 1e-6);
    }

    #[test]
    fn merged_keeps_triangles_front_facing_under_a_mirror() {
        // Hand-built parts may carry a mirroring transform; the loader never does.
        let mirror = Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0));
        let model = model(vec![triangle_part(0, 0, mirror)], vec![object("root", mirror)]);
        let mesh = &model.merged()[0].mesh;
        let normal = Vec3::from(mesh.vertices[0].normal);
        assert!(normal.distance(Vec3::NEG_Z) < 1e-6);
        assert!(face_normal(mesh).distance(normal) < 1e-6, "winding must follow the normal");
        assert_eq!(mesh.vertices[0].tangent[3], -1.0);
    }

    #[test]
    fn merged_object_isolates_one_variant_at_the_origin() {
        let offset = Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0));
        let scaled = offset * Mat4::from_scale(Vec3::splat(2.0));
        let model = model(
            vec![triangle_part(0, 0, Mat4::IDENTITY), triangle_part(0, 1, scaled)],
            vec![object("a", Mat4::IDENTITY), object("b", scaled)],
        );
        let second = model.merged_object(1);
        assert_eq!(second.len(), 1);
        // The layout offset is gone, the scale stays.
        assert_eq!(second[0].mesh.bounds(), (Vec3::ZERO, Vec3::new(2.0, 2.0, 0.0)));
        assert!(model.merged_object(2).is_empty());
    }

    #[test]
    fn to_material_maps_image_indices_to_texture_ids() {
        let material = ModelMaterial {
            base_color_texture: Some(1),
            normal_texture: Some(0),
            orm_texture: Some(7),
            alpha_cutoff: Some(0.5),
            ..ModelMaterial::default()
        };
        let converted = material.to_material(&[TextureId(40), TextureId(41)]);
        assert_eq!(converted.base_color_texture, Some(TextureId(41)));
        assert_eq!(converted.normal_texture, Some(TextureId(40)));
        assert_eq!(converted.orm_texture, None, "an index without an id is left unset");
        assert_eq!(converted.alpha_cutoff, Some(0.5));
        assert!(material.is_cutout());
        assert_eq!(ModelMaterial::default().to_material(&[]), Material::default());
    }

    #[test]
    fn image_kinds_follow_how_materials_use_each_image() {
        let image = |format| ModelImage {
            name: "image".to_owned(),
            data: ImageData::solid([128, 128, 255, 255], format),
        };
        let mut model = model(Vec::new(), Vec::new());
        model.images = vec![
            image(Format::Rgba8Srgb),  // base color
            image(Format::Rgba8Unorm), // normal map
            image(Format::Rgba8Unorm), // ORM
            image(Format::Rgba8Unorm), // normal map in one material, ORM in another
            image(Format::Rgba8Srgb),  // unused
        ];
        model.materials = vec![
            ModelMaterial {
                base_color_texture: Some(0),
                normal_texture: Some(1),
                orm_texture: Some(2),
                ..ModelMaterial::default()
            },
            ModelMaterial { normal_texture: Some(3), ..ModelMaterial::default() },
            ModelMaterial {
                orm_texture: Some(3),
                normal_texture: Some(9),
                ..ModelMaterial::default()
            },
        ];
        use TextureKind::*;
        assert_eq!(model.image_kinds(), [Color, Normal, Data, Data, Color]);
    }
}
