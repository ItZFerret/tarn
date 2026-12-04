//! The glTF 2.0 loader.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use glam::{Mat4, Vec2, Vec3};
use gltf::image::Source as ImageSource;
use gltf::material::AlphaMode;
use gltf::mesh::{Mode, Semantic};
use gltf::{Document, Gltf, Image, Node, Primitive};
use tarn_core::Result;
use tarn_scene::{ImageData, MeshData, Vertex};

use crate::accessor::Elements;
use crate::model::{Model, ModelImage, ModelMaterial, ModelObject, ModelPart, world_bounds};
use crate::uri::{self, Target};
use crate::{apply_alpha, asset_error, load_image, pack_orm, texture};

/// Loads a glTF 2.0 model: a `.gltf` file with its external `.bin` and image
/// files, or a self-contained `.glb` file.
///
/// The result holds everything on the CPU, ready to upload: see [`Model`].
///
/// # What is loaded
///
/// - Every node of every scene that has a mesh, with the transforms of its
///   parents applied. A file without scenes contributes all of its nodes.
/// - Triangle lists, strips and fans, with indices of any width or none.
/// - Positions, normals, tangents and the first texture coordinate set.
///   Missing normals and tangents are generated with
///   [`MeshData::compute_normals`] and [`MeshData::compute_tangents`].
/// - Metallic-roughness materials with base color, normal,
///   metallic-roughness, occlusion and emissive textures in PNG or JPEG,
///   stored as files, data URIs or inside the `.glb`.
/// - Alpha mode `MASK` becomes [`alpha_cutoff`](ModelMaterial::alpha_cutoff).
///   `BLEND` is treated as `MASK` with a cutoff of 0.5, which is what foliage
///   wants; there is no sorted transparency.
/// - A `KHR_texture_transform` on the base color texture is applied to the
///   mesh's texture coordinates, so [`uv_scale`](ModelMaterial::uv_scale)
///   stays 1 and offsets and rotations work too. The other textures of the
///   material are assumed to share it, as exporters write it.
///
/// A node transform that mirrors (negative determinant) would turn triangles
/// inside out. Such parts are stored with the mirror applied to their vertices
/// and removed from [`ModelPart::transform`], so triangles are always
/// counter-clockwise and transforms never mirror.
///
/// The occlusion-roughness-metallic texture is the file's metallic-roughness
/// image itself when its occlusion texture is the same image. Otherwise the
/// two are combined with [`pack_orm`], with an occlusion of 1.0 if the file
/// has none.
///
/// # Poly Haven conventions
///
/// Poly Haven's glTF files leave two things out that their texture file names
/// make up for. Both are recognised by name, next to the glTF's own textures:
///
/// - A metallic-roughness image named `..._arm_...` is an
///   ambient-occlusion/roughness/metallic pack. Its red channel is used as
///   occlusion even though the file declares no occlusion texture.
/// - A base color image named `..._diff_...` that has no alpha channel (it is
///   a JPEG) gets its opacity from a sibling file `..._alpha_...` (`.png` or
///   `.jpg`) if one exists, via [`apply_alpha`]. The material is then alpha
///   tested with a cutoff of 0.5 even if the file calls it opaque.
///
/// # What is not
///
/// Animations, skins, morph targets, cameras, lights, vertex colors, texture
/// samplers (wrap and filter modes) and texture coordinate sets other than the
/// first are ignored or rejected. Anything that cannot be loaded faithfully
/// (point and line primitives, sparse accessors, textures on a second UV set,
/// WebP or KTX images, extensions the file marks as required) fails with an
/// [`Error::Asset`](tarn_core::Error::Asset) that names the file. Malformed
/// files give an error too, never a panic.
///
/// ```no_run
/// # fn main() -> tarn_core::Result<()> {
/// let path = std::path::Path::new("assets/polyhaven/fern_02/fern_02_2k.gltf");
/// let model = tarn_asset::load_gltf(path)?;
/// for (index, object) in model.objects.iter().enumerate() {
///     let triangles: usize =
///         model.merged_object(index).iter().map(|merged| merged.mesh.triangle_count()).sum();
///     println!("{}: {triangles} triangles", object.name);
/// }
/// # Ok(())
/// # }
/// ```
pub fn load_gltf(path: &Path) -> Result<Model> {
    let bytes =
        fs::read(path).map_err(|error| asset_error(path, format!("cannot read file: {error}")))?;
    let Gltf { document, blob } = Gltf::from_slice(&bytes)
        .map_err(|error| asset_error(path, format!("not a valid glTF file: {error}")))?;
    let base = path.parent().unwrap_or(Path::new(""));
    let buffers = load_buffers(path, base, &document, blob)?;

    let mut importer = Importer {
        path,
        base,
        buffers: &buffers,
        images: Vec::new(),
        slots: HashMap::new(),
        materials: Vec::new(),
        uv_transforms: Vec::new(),
        default_material: None,
        meshes: vec![None; document.meshes().len()],
    };
    for material in document.materials() {
        let (material, uv_transform) = importer.material(&material)?;
        importer.materials.push(material);
        importer.uv_transforms.push(uv_transform);
    }

    let (objects, parts) = importer.scene(&document)?;
    let bounds = world_bounds(&parts);
    let name = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(Model {
        name,
        images: importer.images,
        materials: importer.materials,
        objects,
        parts,
        bounds,
    })
}

/// Reads the binary buffers of a document: the `.glb` chunk, external files or
/// data URIs.
fn load_buffers(
    path: &Path,
    base: &Path,
    document: &Document,
    mut blob: Option<Vec<u8>>,
) -> Result<Vec<Vec<u8>>> {
    document
        .buffers()
        .map(|buffer| {
            let data = match buffer.source() {
                gltf::buffer::Source::Bin => blob.take().ok_or_else(|| {
                    asset_error(path, "a buffer refers to a binary chunk the file does not have")
                })?,
                gltf::buffer::Source::Uri(uri) => uri::read(path, base, uri)?,
            };
            if data.len() < buffer.length() {
                return Err(asset_error(
                    path,
                    format!(
                        "buffer {} holds {} bytes but the file declares {}",
                        buffer.index(),
                        data.len(),
                        buffer.length()
                    ),
                ));
            }
            Ok(data)
        })
        .collect()
}

/// A `KHR_texture_transform`: how a material's textures are placed in UV space.
#[derive(Clone, Copy, Debug, PartialEq)]
struct UvTransform {
    offset: Vec2,
    rotation: f32,
    scale: Vec2,
}

impl UvTransform {
    /// Where the texture is sampled for a mesh texture coordinate.
    fn apply(&self, uv: Vec2) -> Vec2 {
        let (sin, cos) = self.rotation.sin_cos();
        let scaled = uv * self.scale;
        self.offset + Vec2::new(cos * scaled.x + sin * scaled.y, cos * scaled.y - sin * scaled.x)
    }

    /// Whether the transform turns or flips the texture, which changes the
    /// tangent directions and not just where texels land.
    fn reorients(&self) -> bool {
        self.rotation != 0.0 || self.scale.x < 0.0 || self.scale.y < 0.0
    }
}

/// Identifies a decoded texture so that it is decoded only once.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum ImageKey {
    /// A glTF image, decoded as color (sRGB) or as data (linear).
    Plain { image: usize, srgb: bool },
    /// An ORM texture packed from the given glTF images.
    Packed { occlusion: Option<usize>, metal_rough: Option<usize> },
}

/// Where a decoded texture ended up.
#[derive(Clone, Copy)]
struct Slot {
    /// Index into the model's images.
    index: usize,
    /// Whether opacity was merged in from a separate alpha map.
    has_alpha_map: bool,
}

/// An image decoded from a glTF file.
struct Decoded {
    name: String,
    data: ImageData,
    /// Whether the encoded image had an alpha channel of its own.
    has_alpha: bool,
    /// The file it came from, unless it was embedded.
    file: Option<PathBuf>,
}

/// The primitives of one glTF mesh: geometry and material index.
type MeshPrimitives = Vec<(MeshData, usize)>;

/// The state of one import.
struct Importer<'a> {
    /// The glTF file, for error messages.
    path: &'a Path,
    /// The folder relative URIs are resolved against.
    base: &'a Path,
    /// The contents of each glTF buffer.
    buffers: &'a [Vec<u8>],
    images: Vec<ModelImage>,
    /// The textures decoded so far.
    slots: HashMap<ImageKey, Slot>,
    materials: Vec<ModelMaterial>,
    /// The texture transform of each material, to bake into its meshes.
    uv_transforms: Vec<Option<UvTransform>>,
    /// Index of the material added for geometry without one, once needed.
    default_material: Option<usize>,
    /// The meshes converted so far, by glTF mesh index. A mesh used by several
    /// nodes is converted once and copied.
    meshes: Vec<Option<MeshPrimitives>>,
}

impl Importer<'_> {
    /// Converts one material and decodes the textures it uses.
    fn material(
        &mut self,
        material: &gltf::Material,
    ) -> Result<(ModelMaterial, Option<UvTransform>)> {
        let index = material.index().unwrap_or_default();
        let name = material.name().map_or_else(|| format!("material{index}"), str::to_owned);
        let pbr = material.pbr_metallic_roughness();
        // Rejects textures that sample anything but the first UV set.
        let check_uv_set = |texture: &str, set: u32| {
            if set == 0 {
                return Ok(());
            }
            Err(asset_error(
                self.path,
                format!(
                    "material `{name}`: the {texture} texture uses texture coordinate set {set}; \
                     only set 0 is supported"
                ),
            ))
        };
        let info_uv_set = |info: &gltf::texture::Info| {
            info.texture_transform()
                .and_then(|transform| transform.tex_coord())
                .unwrap_or(info.tex_coord())
        };

        let mut alpha_cutoff = match material.alpha_mode() {
            AlphaMode::Opaque => None,
            AlphaMode::Mask => Some(material.alpha_cutoff().unwrap_or(0.5)),
            AlphaMode::Blend => Some(0.5),
        };

        let base_color = pbr.base_color_texture();
        let metal_rough = pbr.metallic_roughness_texture();
        let emissive = material.emissive_texture();
        let normal = material.normal_texture();
        let occlusion = material.occlusion_texture();
        for (texture, info) in [
            ("base color", &base_color),
            ("metallic-roughness", &metal_rough),
            ("emissive", &emissive),
        ] {
            if let Some(info) = info {
                check_uv_set(texture, info_uv_set(info))?;
            }
        }
        if let Some(normal) = &normal {
            check_uv_set("normal", normal.tex_coord())?;
        }
        if let Some(occlusion) = &occlusion {
            check_uv_set("occlusion", occlusion.tex_coord())?;
        }

        let uv_transform = [&base_color, &metal_rough, &emissive]
            .into_iter()
            .flatten()
            .find_map(|info| info.texture_transform())
            .map(|transform| UvTransform {
                offset: Vec2::from(transform.offset()),
                rotation: transform.rotation(),
                scale: Vec2::from(transform.scale()),
            })
            .filter(|transform| {
                *transform != UvTransform { offset: Vec2::ZERO, rotation: 0.0, scale: Vec2::ONE }
            });

        let base_color_texture = match &base_color {
            Some(info) => {
                let slot = self.plain_image(&info.texture().source(), true)?;
                if slot.has_alpha_map {
                    alpha_cutoff.get_or_insert(0.5);
                }
                Some(slot.index)
            }
            None => None,
        };
        let normal_texture = match &normal {
            Some(normal) => Some(self.plain_image(&normal.texture().source(), false)?.index),
            None => None,
        };
        let emissive_texture = match &emissive {
            Some(info) => Some(self.plain_image(&info.texture().source(), true)?.index),
            None => None,
        };
        let orm_texture = self.orm_image(
            occlusion.map(|occlusion| occlusion.texture().source()),
            metal_rough.map(|info| info.texture().source()),
        )?;

        let strength = material.emissive_strength().unwrap_or(1.0);
        let converted = ModelMaterial {
            name,
            base_color: pbr.base_color_factor(),
            emissive: material.emissive_factor().map(|channel| channel * strength),
            roughness: pbr.roughness_factor(),
            metallic: pbr.metallic_factor(),
            base_color_texture,
            normal_texture,
            orm_texture,
            emissive_texture,
            alpha_cutoff,
            double_sided: material.double_sided(),
            uv_scale: 1.0,
        };
        Ok((converted, uv_transform))
    }

    /// Reads and decodes one glTF image.
    fn decode(&self, image: &Image, srgb: bool) -> Result<Decoded> {
        let name = image_name(image);
        match image.source() {
            ImageSource::View { view, .. } => {
                let bytes = self
                    .buffers
                    .get(view.buffer().index())
                    .zip(view.offset().checked_add(view.length()))
                    .and_then(|(buffer, end)| buffer.get(view.offset()..end))
                    .ok_or_else(|| {
                        let message = format!("image {} lies outside its buffer", image.index());
                        asset_error(self.path, message)
                    })?;
                let (data, has_alpha) = texture::decode(bytes, srgb, self.path)?;
                Ok(Decoded { name, data, has_alpha, file: None })
            }
            ImageSource::Uri { uri, .. } => match uri::resolve(self.path, self.base, uri)? {
                Target::Embedded(bytes) => {
                    let (data, has_alpha) = texture::decode(&bytes, srgb, self.path)?;
                    Ok(Decoded { name, data, has_alpha, file: None })
                }
                Target::File(file) => {
                    let bytes = fs::read(&file).map_err(|error| {
                        let message = format!("cannot read `{}`: {error}", file.display());
                        asset_error(self.path, message)
                    })?;
                    let (data, has_alpha) = texture::decode(&bytes, srgb, &file)?;
                    Ok(Decoded { name, data, has_alpha, file: Some(file) })
                }
            },
        }
    }

    /// The model image for a glTF image used as it is, decoding it on first
    /// use. Color images pick up a Poly Haven alpha map if there is one.
    fn plain_image(&mut self, image: &Image, srgb: bool) -> Result<Slot> {
        let key = ImageKey::Plain { image: image.index(), srgb };
        if let Some(slot) = self.slots.get(&key) {
            return Ok(*slot);
        }
        let mut decoded = self.decode(image, srgb)?;
        let alpha_map = match &decoded.file {
            Some(file) if srgb && !decoded.has_alpha => alpha_map_for(file),
            _ => None,
        };
        if let Some(alpha_map) = &alpha_map {
            apply_alpha(&mut decoded.data, &load_image(alpha_map, false)?)?;
        }
        Ok(self.add_image(key, decoded.name, decoded.data, alpha_map.is_some()))
    }

    /// The model image holding occlusion, roughness and metallic for a
    /// material with the given occlusion and metallic-roughness images.
    fn orm_image(
        &mut self,
        occlusion: Option<Image>,
        metal_rough: Option<Image>,
    ) -> Result<Option<usize>> {
        let (occlusion_index, metal_rough_index) =
            (occlusion.as_ref().map(Image::index), metal_rough.as_ref().map(Image::index));
        let Some(first) = metal_rough.as_ref().or(occlusion.as_ref()) else {
            return Ok(None);
        };
        // Already in the packed layout: one image for both, or a Poly Haven
        // `arm` map whose red channel is occlusion without the file saying so.
        let packed_in_file = match &metal_rough {
            Some(metal_rough) => {
                occlusion_index == metal_rough_index
                    || (occlusion.is_none() && is_arm_map(metal_rough))
            }
            None => false,
        };
        if packed_in_file {
            return Ok(Some(self.plain_image(first, false)?.index));
        }

        let key = ImageKey::Packed { occlusion: occlusion_index, metal_rough: metal_rough_index };
        if let Some(slot) = self.slots.get(&key) {
            return Ok(Some(slot.index));
        }
        let name = format!("{} (ORM)", image_name(first));
        let occlusion = occlusion.map(|image| self.decode(&image, false)).transpose()?;
        let metal_rough = metal_rough.map(|image| self.decode(&image, false)).transpose()?;
        let (occlusion, metal_rough) = (
            occlusion.as_ref().map(|image| &image.data),
            metal_rough.as_ref().map(|image| &image.data),
        );
        let packed = pack_orm(occlusion, metal_rough, metal_rough)
            .map_err(|error| asset_error(self.path, format!("texture `{name}`: {error}")))?;
        Ok(Some(self.add_image(key, name, packed, false).index))
    }

    /// Stores a finished texture and remembers it under `key`.
    fn add_image(
        &mut self,
        key: ImageKey,
        name: String,
        data: ImageData,
        has_alpha_map: bool,
    ) -> Slot {
        let slot = Slot { index: self.images.len(), has_alpha_map };
        self.images.push(ModelImage { name, data });
        self.slots.insert(key, slot);
        slot
    }

    /// Walks the node hierarchy and returns the objects and parts found.
    fn scene(&mut self, document: &Document) -> Result<(Vec<ModelObject>, Vec<ModelPart>)> {
        let mut roots: Vec<Node> = document.scenes().flat_map(|scene| scene.nodes()).collect();
        if document.scenes().len() == 0 {
            // A file without scenes: every node that is nobody's child is a root.
            let mut is_child = vec![false; document.nodes().len()];
            for child in document.nodes().flat_map(|node| node.children()) {
                is_child[child.index()] = true;
            }
            roots = document.nodes().filter(|node| !is_child[node.index()]).collect();
        }

        let mut objects = Vec::new();
        let mut parts = Vec::new();
        let mut visited = vec![false; document.nodes().len()];
        for root in roots {
            if visited[root.index()] {
                // The same root listed by several scenes is loaded once.
                continue;
            }
            let object = objects.len();
            let parts_before = parts.len();
            let mut pending = vec![(root.clone(), Mat4::IDENTITY)];
            while let Some((node, parent_transform)) = pending.pop() {
                if std::mem::replace(&mut visited[node.index()], true) {
                    let message = format!("node {} is reachable more than once", node.index());
                    return Err(asset_error(self.path, message));
                }
                let transform =
                    parent_transform * Mat4::from_cols_array_2d(&node.transform().matrix());
                if let Some(mesh) = node.mesh() {
                    let name = node
                        .name()
                        .or(mesh.name())
                        .map_or_else(|| format!("node{}", node.index()), str::to_owned);
                    for (mesh_data, material) in self.mesh(&mesh)? {
                        parts.push(place(name.clone(), object, mesh_data, material, transform));
                    }
                }
                // Reversed so that children are visited in file order.
                let children: Vec<Node> = node.children().collect();
                pending.extend(children.into_iter().rev().map(|child| (child, transform)));
            }
            if parts.len() > parts_before {
                objects.push(ModelObject {
                    name: root
                        .name()
                        .map_or_else(|| format!("node{}", root.index()), str::to_owned),
                    transform: Mat4::from_cols_array_2d(&root.transform().matrix()),
                });
            }
        }
        Ok((objects, parts))
    }

    /// The converted primitives of a mesh, converting it on first use.
    fn mesh(&mut self, mesh: &gltf::Mesh) -> Result<MeshPrimitives> {
        if let Some(converted) = &self.meshes[mesh.index()] {
            return Ok(converted.clone());
        }
        let name = mesh.name().map_or_else(|| format!("mesh{}", mesh.index()), str::to_owned);
        let mut converted = Vec::new();
        for primitive in mesh.primitives() {
            let material = match primitive.material().index() {
                Some(material) => material,
                None => *self.default_material.get_or_insert_with(|| {
                    self.materials.push(ModelMaterial::default());
                    self.uv_transforms.push(None);
                    self.materials.len() - 1
                }),
            };
            let label = format!("mesh `{name}` primitive {}", primitive.index());
            let uv_transform = self.uv_transforms[material];
            converted.push((self.primitive(&primitive, &label, uv_transform)?, material));
        }
        self.meshes[mesh.index()] = Some(converted.clone());
        Ok(converted)
    }

    /// Converts one primitive to an indexed triangle list. `label` names it in
    /// error messages.
    fn primitive(
        &self,
        primitive: &Primitive,
        label: &str,
        uv_transform: Option<UvTransform>,
    ) -> Result<MeshData> {
        let error = |message: String| asset_error(self.path, format!("{label}: {message}"));
        let mode = primitive.mode();
        if !matches!(mode, Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan) {
            return Err(error(format!("{mode:?} primitives are not supported, only triangles")));
        }

        let positions = self
            .attribute::<3>(primitive, &Semantic::Positions, label)?
            .ok_or_else(|| error("there is no POSITION attribute".to_owned()))?;
        let normals = self.attribute::<3>(primitive, &Semantic::Normals, label)?;
        let tangents = self.attribute::<4>(primitive, &Semantic::Tangents, label)?;
        let uvs = self.attribute::<2>(primitive, &Semantic::TexCoords(0), label)?;
        let count = positions.len();
        let attribute_counts = [
            ("NORMAL", normals.as_ref().map(Vec::len)),
            ("TANGENT", tangents.as_ref().map(Vec::len)),
            ("TEXCOORD_0", uvs.as_ref().map(Vec::len)),
        ];
        for (attribute, attribute_count) in attribute_counts {
            if attribute_count.is_some_and(|attribute_count| attribute_count != count) {
                return Err(error(format!("{attribute} and POSITION have different counts")));
            }
        }
        let vertex_count =
            u32::try_from(count).map_err(|_| error("too many vertices".to_owned()))?;

        let indices = match primitive.indices() {
            Some(accessor) => {
                let what = format!("{label} indices");
                Elements::locate(self.path, self.buffers, &accessor, &what)?
                    .indices()
                    .ok_or_else(|| error("indices must be unsigned integers".to_owned()))?
            }
            None => (0..vertex_count).collect(),
        };
        if let Some(index) = indices.iter().find(|&&index| index >= vertex_count) {
            return Err(error(format!("index {index} is out of range for {count} vertices")));
        }
        let indices = match mode {
            Mode::TriangleStrip => strip_to_list(&indices),
            Mode::TriangleFan => fan_to_list(&indices),
            _ if indices.len().is_multiple_of(3) => indices,
            _ => return Err(error("the index count is not a multiple of three".to_owned())),
        };

        let vertices = positions
            .iter()
            .enumerate()
            .map(|(index, &position)| Vertex {
                position,
                normal: normals.as_ref().map_or([0.0; 3], |normals| {
                    Vec3::from(normals[index]).try_normalize().unwrap_or(Vec3::Y).to_array()
                }),
                tangent: tangents.as_ref().map_or([0.0; 4], |tangents| {
                    let [x, y, z, sign] = tangents[index];
                    let tangent = Vec3::new(x, y, z).try_normalize().unwrap_or(Vec3::X);
                    tangent.extend(if sign < 0.0 { -1.0 } else { 1.0 }).to_array()
                }),
                uv: uvs.as_ref().map_or([0.0; 2], |uvs| {
                    let uv = Vec2::from(uvs[index]);
                    uv_transform.map_or(uv, |transform| transform.apply(uv)).to_array()
                }),
            })
            .collect();
        let mut mesh = MeshData { vertices, indices };
        if normals.is_none() {
            mesh.compute_normals();
        }
        if tangents.is_none() || uv_transform.is_some_and(|transform| transform.reorients()) {
            mesh.compute_tangents();
        }
        Ok(mesh)
    }

    /// Reads a vertex attribute with `N` components, if the primitive has it.
    fn attribute<const N: usize>(
        &self,
        primitive: &Primitive,
        semantic: &Semantic,
        label: &str,
    ) -> Result<Option<Vec<[f32; N]>>> {
        let Some(accessor) = primitive.get(semantic) else {
            return Ok(None);
        };
        let what = format!("{label} {}", semantic.to_string());
        let elements = Elements::locate(self.path, self.buffers, &accessor, &what)?;
        if elements.components() != N {
            let found = elements.components();
            let message = format!("{what}: expected {N} components per element, found {found}");
            return Err(asset_error(self.path, message));
        }
        Ok(Some(elements.floats()))
    }
}

/// Builds the part for a mesh placed by a node, undoing a mirroring transform.
fn place(
    name: String,
    object: usize,
    mut mesh: MeshData,
    material: usize,
    mut transform: Mat4,
) -> ModelPart {
    if transform.determinant() < 0.0 {
        // Move the mirror from the transform into the vertices: mirroring both
        // along X cancels out, and leaves a transform that does not mirror.
        for vertex in &mut mesh.vertices {
            vertex.position[0] = -vertex.position[0];
            vertex.normal[0] = -vertex.normal[0];
            vertex.tangent[0] = -vertex.tangent[0];
            // A mirror flips the handedness of the tangent frame.
            vertex.tangent[3] = -vertex.tangent[3];
        }
        // It also turns triangles inside out; swapping two corners undoes that.
        for triangle in mesh.indices.as_chunks_mut::<3>().0 {
            triangle.swap(1, 2);
        }
        transform *= Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
    }
    ModelPart { name, object, mesh, material, transform }
}

/// The name a glTF image goes by: the file it is read from, else its name in
/// the glTF file.
fn image_name(image: &Image) -> String {
    let file_name = match image.source() {
        ImageSource::Uri { uri, .. } if !uri.starts_with("data:") => {
            Some(uri.rsplit('/').next().unwrap_or(uri))
        }
        _ => None,
    };
    file_name.or(image.name()).map_or_else(|| format!("image{}", image.index()), str::to_owned)
}

/// Converts a triangle strip to a triangle list, keeping the winding.
fn strip_to_list(indices: &[u32]) -> Vec<u32> {
    indices
        .windows(3)
        .enumerate()
        .flat_map(|(triangle, corners)| {
            // Every other triangle of a strip is wound the opposite way.
            if triangle.is_multiple_of(2) {
                [corners[0], corners[1], corners[2]]
            } else {
                [corners[1], corners[0], corners[2]]
            }
        })
        .collect()
}

/// Converts a triangle fan to a triangle list.
fn fan_to_list(indices: &[u32]) -> Vec<u32> {
    let Some((&center, rim)) = indices.split_first() else {
        return Vec::new();
    };
    rim.windows(2).flat_map(|edge| [center, edge[0], edge[1]]).collect()
}

/// Whether a metallic-roughness image is a Poly Haven `arm` map, which also
/// carries ambient occlusion in its red channel.
fn is_arm_map(image: &Image) -> bool {
    let is_arm = |name: &str| {
        let stem = name.rsplit('/').next().unwrap_or(name);
        let stem = stem.rsplit_once('.').map_or(stem, |(stem, _)| stem);
        stem.contains("_arm_") || stem.ends_with("_arm")
    };
    match image.source() {
        ImageSource::Uri { uri, .. } if !uri.starts_with("data:") => is_arm(uri),
        _ => image.name().is_some_and(is_arm),
    }
}

/// The Poly Haven alpha map that belongs to a diffuse map, if it exists:
/// `fern_02_diff_2k.jpg` has its opacity in `fern_02_alpha_2k.png`.
fn alpha_map_for(diffuse: &Path) -> Option<PathBuf> {
    let name = diffuse.file_name()?.to_str()?;
    let (stem, extension) = name.rsplit_once('.')?;
    let (before, after) = stem.rsplit_once("_diff_")?;
    ["png", "jpg", extension]
        .into_iter()
        .map(|extension| diffuse.with_file_name(format!("{before}_alpha_{after}.{extension}")))
        .find(|candidate| candidate.is_file())
}

#[cfg(test)]
#[path = "gltf_tests.rs"]
mod tests;
