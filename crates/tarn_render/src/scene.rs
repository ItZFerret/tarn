//! The GPU scene: meshes, textures, materials and instances, mirrored into
//! bindless tables that every pass (rasterized or ray traced) reads.

use bytemuck::{Pod, Zeroable};
use tarn_core::math::*;
use tarn_core::{Error, Handle, Result};
use tarn_rhi::*;
use tarn_scene::*;

/// Mirrors `MeshInfo` in `shaders/core/scene.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MeshInfo {
    vertex_buffer: u32,
    index_buffer: u32,
    index_count: u32,
    /// Index of the material every instance drawn with this mesh uses in
    /// place of its own, or `u32::MAX` for none.
    material: u32,
}

/// Mirrors `MaterialInfo` in `shaders/core/scene.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MaterialInfo {
    base_color: [f32; 4],
    emissive: [f32; 3],
    roughness: f32,
    metallic: f32,
    alpha_cutoff: f32,
    uv_scale: f32,
    flags: u32,
    base_color_texture: u32,
    normal_texture: u32,
    orm_texture: u32,
    emissive_texture: u32,
}

const MATERIAL_ALPHA_TEST: u32 = 1;
const MATERIAL_DOUBLE_SIDED: u32 = 2;
/// Ray-tracing instance masks. Mirror `RAY_MASK_*` in
/// `shaders/core/scene.hlsl`: the ground of a landscape, and everything else.
const RAY_MASK_LAND: u8 = 1;
const RAY_MASK_PROPS: u8 = 2;
const MATERIAL_TERRAIN: u32 = 4;
const MATERIAL_EVERGREEN: u32 = 8;
const MATERIAL_DECIDUOUS: u32 = 16;

/// Mirrors `InstanceInfo` in `shaders/core/scene.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceInfo {
    world: [[f32; 4]; 3],
    prev_world: [[f32; 4]; 3],
    mesh: u32,
    material: u32,
    flags: u32,
    _pad: u32,
}

fn rows(matrix: &Mat4) -> [[f32; 4]; 3] {
    [matrix.row(0).to_array(), matrix.row(1).to_array(), matrix.row(2).to_array()]
}

pub(crate) struct GpuMesh {
    pub(crate) vertices: Handle<Buffer>,
    pub(crate) indices: Handle<Buffer>,
    pub(crate) index_count: u32,
    /// Bounding sphere in mesh space: center and radius.
    pub(crate) bounds: (Vec3, f32),
    /// Bottom-level acceleration structure for ray tracing. Meshes that
    /// are only drawn as a level of detail of another mesh have none.
    pub(crate) blas: Option<Handle<Buffer>>,
    /// Levels of detail: the mesh to rasterize in place of this one while
    /// an instance is nearer than the given distance, nearest first. Empty
    /// means this mesh is drawn at every distance.
    pub(crate) lods: Vec<(MeshId, f32)>,
    /// The material this mesh is drawn with whatever its instance says.
    /// For levels of detail that need their own textures (imposters).
    pub(crate) material: Option<MaterialId>,
}

#[derive(Clone, Copy)]
pub(crate) struct Instance {
    pub(crate) mesh: MeshId,
    pub(crate) material: MaterialId,
    pub(crate) world: Mat4,
    pub(crate) prev_world: Mat4,
    pub(crate) alive: bool,
}

/// A structured buffer that is recreated larger when it runs out of room.
struct Table {
    name: &'static str,
    stride: u32,
    buffer: Option<Handle<Buffer>>,
    capacity: u64,
}

impl Table {
    fn new(name: &'static str, stride: usize) -> Self {
        Self { name, stride: stride as u32, buffer: None, capacity: 0 }
    }

    /// Replaces the table's contents with `data` (a whole number of elements).
    fn upload(&mut self, device: &mut Device, data: &[u8]) -> Result<Handle<Buffer>> {
        let count = (data.len() as u64 / u64::from(self.stride)).max(1);
        if self.buffer.is_none() || count > self.capacity {
            if let Some(old) = self.buffer.take() {
                device.destroy_buffer(old);
            }
            self.capacity = count.next_power_of_two().max(64);
            self.buffer = Some(device.create_buffer(&BufferDesc::structured(
                self.name,
                self.capacity,
                self.stride,
                BufferUsage::SHADER_READ,
            ))?);
        }
        let buffer = self.buffer.expect("created above");
        device.write_buffer(buffer, 0, data)?;
        device.transition_buffer(buffer, ResourceState::ShaderRead);
        Ok(buffer)
    }

    fn srv(&self, device: &Device) -> u32 {
        self.buffer.map_or(u32::MAX, |buffer| device.buffer_srv(buffer))
    }
}

/// One instanced draw: a run of entries in the draw list that share a mesh.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DrawBatch {
    pub(crate) mesh: MeshId,
    pub(crate) double_sided: bool,
    pub(crate) first: u32,
    pub(crate) count: u32,
    /// Distance from the camera to the nearest instance in the batch.
    distance: f32,
}

/// Everything in the world that is made of triangles.
pub(crate) struct GpuScene {
    pub(crate) meshes: Vec<GpuMesh>,
    textures: Vec<Handle<Texture>>,
    materials: Vec<Material>,
    pub(crate) instances: Vec<Instance>,
    free_instances: Vec<u32>,

    mesh_table: Table,
    material_table: Table,
    instance_table: Table,
    /// Live instances grouped by cell; rebuilt when instances change.
    draw_order: Vec<DrawItem>,
    /// Runs of `draw_order` that lie close together.
    cells: Vec<DrawCell>,
    /// This frame's visible instances per mesh, for single-sided and
    /// double-sided materials.
    buckets: Vec<[Bucket; 2]>,
    /// Indices of the instances visible this frame, in draw order.
    visible: Vec<u32>,
    draw_list: Table,
    /// How far each entry of `visible` has dissolved into the next level
    /// of detail (see [`lod_draws`]).
    fades: Vec<u32>,
    fade_list: Table,
    pub(crate) batches: Vec<DrawBatch>,

    meshes_dirty: bool,
    materials_dirty: bool,
    /// Instances changed this frame: tables and draw list must be rebuilt.
    instances_dirty: bool,
    /// Instances changed last frame: one more upload makes the "previous"
    /// transforms catch up with the current ones.
    instances_settling: bool,
    /// Bumped whenever instances change. The reference renderer restarts its
    /// accumulation when it sees a new value.
    pub(crate) instance_generation: u64,
    /// The top-level acceleration structure over all live instances.
    tlas: Tlas,

    white: TextureId,
    flat_normal: TextureId,
    /// The material landscape tiles use, whose look is computed by
    /// `shaders/terrain/terrain_material.hlsl` instead of read from textures.
    terrain_material: Option<MaterialId>,
}

impl GpuScene {
    pub(crate) fn new(device: &mut Device) -> Result<Self> {
        let mut scene = Self {
            meshes: Vec::new(),
            textures: Vec::new(),
            materials: Vec::new(),
            instances: Vec::new(),
            free_instances: Vec::new(),
            mesh_table: Table::new("mesh table", size_of::<MeshInfo>()),
            material_table: Table::new("material table", size_of::<MaterialInfo>()),
            instance_table: Table::new("instance table", size_of::<InstanceInfo>()),
            draw_order: Vec::new(),
            cells: Vec::new(),
            buckets: Vec::new(),
            visible: Vec::new(),
            draw_list: Table::new("draw list", size_of::<u32>()),
            fades: Vec::new(),
            fade_list: Table::new("draw list fades", size_of::<u32>()),
            batches: Vec::new(),
            meshes_dirty: true,
            materials_dirty: true,
            instances_dirty: true,
            instances_settling: false,
            instance_generation: 0,
            tlas: device.create_tlas(1024)?,
            white: TextureId(0),
            flat_normal: TextureId(0),
            terrain_material: None,
        };
        scene.white =
            scene.add_texture(device, &ImageData::solid([255; 4], Format::Rgba8Unorm), "white")?;
        scene.flat_normal = scene.add_texture(
            device,
            &ImageData::solid([128, 128, 255, 255], Format::Rgba8Unorm),
            "flat normal",
        )?;
        Ok(scene)
    }

    /// Uploads a mesh. With `traceable` it also gets an acceleration
    /// structure, which instances need; without, it can only serve as a
    /// level of detail of another mesh.
    pub(crate) fn add_mesh(
        &mut self,
        device: &mut Device,
        mesh: &MeshData,
        traceable: bool,
    ) -> Result<MeshId> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return Err(Error::Asset("a mesh needs at least one triangle".into()));
        }
        let id = MeshId(self.meshes.len() as u32);
        let vertices = device.create_buffer_with_data(
            &BufferDesc::structured(
                &format!("mesh {} vertices", id.0),
                mesh.vertices.len() as u64,
                size_of::<Vertex>() as u32,
                BufferUsage::SHADER_READ,
            ),
            bytemuck::cast_slice(&mesh.vertices),
        )?;
        let indices = device.create_buffer_with_data(
            &BufferDesc::raw(
                &format!("mesh {} indices", id.0),
                mesh.indices.len() as u64 * 4,
                BufferUsage::SHADER_READ | BufferUsage::INDEX,
            ),
            bytemuck::cast_slice(&mesh.indices),
        )?;
        device.transition_buffer(vertices, ResourceState::ShaderRead);
        device.transition_buffer(indices, ResourceState::ShaderRead);

        let blas = if traceable {
            Some(device.build_blas(
                &format!("mesh {} blas", id.0),
                &BlasGeometry {
                    vertex_buffer: vertices,
                    vertex_count: mesh.vertices.len() as u32,
                    vertex_stride: size_of::<Vertex>() as u32,
                    index_buffer: indices,
                    index_count: mesh.indices.len() as u32,
                    opaque: true,
                },
            )?)
        } else {
            None
        };

        let (min, max) = mesh.bounds();
        let center = (min + max) * 0.5;
        let radius = mesh
            .vertices
            .iter()
            .map(|vertex| Vec3::from(vertex.position).distance(center))
            .fold(0.0, f32::max);
        self.meshes.push(GpuMesh {
            vertices,
            indices,
            index_count: mesh.indices.len() as u32,
            bounds: (center, radius),
            blas,
            lods: Vec::new(),
            material: None,
        });
        self.meshes_dirty = true;
        Ok(id)
    }

    /// Declares the levels of detail of `mesh`: see [`GpuMesh::lods`].
    pub(crate) fn set_mesh_lods(&mut self, mesh: MeshId, lods: &[(MeshId, f32)]) {
        assert!(lods.iter().all(|(lod, _)| (lod.0 as usize) < self.meshes.len()), "unknown mesh");
        self.meshes[mesh.0 as usize].lods = lods.to_vec();
        self.instances_dirty = true; // cells record how far their contents reach
    }

    /// Makes every instance drawn with `mesh` use `material`: see
    /// [`GpuMesh::material`].
    pub(crate) fn set_mesh_material(&mut self, mesh: MeshId, material: MaterialId) {
        assert!((material.0 as usize) < self.materials.len(), "unknown material");
        self.meshes[mesh.0 as usize].material = Some(material);
        self.meshes_dirty = true;
    }

    pub(crate) fn add_texture(
        &mut self,
        device: &mut Device,
        image: &ImageData,
        name: &str,
    ) -> Result<TextureId> {
        let mut image = image.clone();
        image.generate_mips();
        let desc = TextureDesc::new_2d(
            name,
            image.width,
            image.height,
            image.format,
            TextureUsage::SAMPLED | TextureUsage::UPLOADED,
        )
        .with_mips(image.mips.len() as u32);
        let texture = device.create_texture(&desc)?;
        for (mip, data) in image.mips.iter().enumerate() {
            device.upload_texture(texture, mip as u32, 0, data)?;
        }
        device.transition_texture(texture, ResourceState::ShaderRead);
        self.textures.push(texture);
        Ok(TextureId(self.textures.len() as u32 - 1))
    }

    pub(crate) fn add_material(&mut self, material: Material) -> MaterialId {
        self.materials.push(material);
        self.materials_dirty = true;
        MaterialId(self.materials.len() as u32 - 1)
    }

    /// Registers the material that marks a mesh as landscape.
    pub(crate) fn add_terrain_material(&mut self) -> MaterialId {
        let id = self.add_material(Material { roughness: 0.9, ..Material::default() });
        self.terrain_material = Some(id);
        id
    }

    /// Bindless index of a texture added with [`add_texture`](Self::add_texture).
    pub(crate) fn texture_srv(&self, device: &Device, id: TextureId) -> u32 {
        device.texture_srv(self.textures[id.0 as usize])
    }

    pub(crate) fn set_material(&mut self, id: MaterialId, material: Material) {
        self.materials[id.0 as usize] = material;
        self.materials_dirty = true;
        self.instances_dirty = true; // double-sidedness affects batching
    }

    pub(crate) fn add_instance(
        &mut self,
        mesh: MeshId,
        material: MaterialId,
        world: Mat4,
    ) -> InstanceId {
        assert!((mesh.0 as usize) < self.meshes.len(), "unknown mesh");
        assert!(
            self.meshes[mesh.0 as usize].blas.is_some(),
            "a mesh uploaded as a level of detail cannot be instanced"
        );
        assert!((material.0 as usize) < self.materials.len(), "unknown material");
        let instance = Instance { mesh, material, world, prev_world: world, alive: true };
        self.instances_dirty = true;
        if let Some(index) = self.free_instances.pop() {
            self.instances[index as usize] = instance;
            InstanceId(index)
        } else {
            self.instances.push(instance);
            InstanceId(self.instances.len() as u32 - 1)
        }
    }

    pub(crate) fn set_transform(&mut self, id: InstanceId, world: Mat4) {
        let instance = &mut self.instances[id.0 as usize];
        if instance.world != world {
            instance.world = world;
            self.instances_dirty = true;
        }
    }

    pub(crate) fn remove_instance(&mut self, id: InstanceId) {
        let instance = &mut self.instances[id.0 as usize];
        if instance.alive {
            instance.alive = false;
            self.free_instances.push(id.0);
            self.instances_dirty = true;
        }
    }

    pub(crate) fn material(&self, id: MaterialId) -> &Material {
        &self.materials[id.0 as usize]
    }

    /// Brings the GPU tables up to date. Call once per frame before drawing.
    pub(crate) fn sync(&mut self, device: &mut Device) -> Result<()> {
        if self.meshes_dirty {
            let table: Vec<MeshInfo> = self
                .meshes
                .iter()
                .map(|mesh| MeshInfo {
                    vertex_buffer: device.buffer_srv(mesh.vertices),
                    index_buffer: device.buffer_srv(mesh.indices),
                    index_count: mesh.index_count,
                    material: mesh.material.map_or(u32::MAX, |material| material.0),
                })
                .collect();
            self.mesh_table.upload(device, bytemuck::cast_slice(&table))?;
            self.meshes_dirty = false;
        }

        if self.materials_dirty {
            let srv = |id: Option<TextureId>, fallback: TextureId| {
                device.texture_srv(self.textures[id.unwrap_or(fallback).0 as usize])
            };
            let terrain = self.terrain_material;
            let table: Vec<MaterialInfo> = self
                .materials
                .iter()
                .enumerate()
                .map(|(index, material)| MaterialInfo {
                    base_color: material.base_color,
                    emissive: material.emissive,
                    roughness: material.roughness,
                    metallic: material.metallic,
                    alpha_cutoff: material.alpha_cutoff.unwrap_or(0.0),
                    uv_scale: material.uv_scale,
                    flags: if material.alpha_cutoff.is_some() { MATERIAL_ALPHA_TEST } else { 0 }
                        | if material.double_sided { MATERIAL_DOUBLE_SIDED } else { 0 }
                        | if terrain == Some(MaterialId(index as u32)) {
                            MATERIAL_TERRAIN
                        } else {
                            0
                        }
                        | match material.foliage {
                            Foliage::None => 0,
                            Foliage::Evergreen => MATERIAL_EVERGREEN,
                            Foliage::Deciduous => MATERIAL_DECIDUOUS,
                        },
                    base_color_texture: srv(material.base_color_texture, self.white),
                    normal_texture: srv(material.normal_texture, self.flat_normal),
                    orm_texture: srv(material.orm_texture, self.white),
                    emissive_texture: srv(material.emissive_texture, self.white),
                })
                .collect();
            self.material_table.upload(device, bytemuck::cast_slice(&table))?;
            self.materials_dirty = false;
        }

        if self.instances_dirty || self.instances_settling {
            let table: Vec<InstanceInfo> = self
                .instances
                .iter()
                .map(|instance| InstanceInfo {
                    world: rows(&instance.world),
                    prev_world: rows(&instance.prev_world),
                    mesh: instance.mesh.0,
                    material: instance.material.0,
                    flags: 0,
                    _pad: 0,
                })
                .collect();
            self.instance_table.upload(device, bytemuck::cast_slice(&table))?;
            if self.instances_dirty {
                self.rebuild_draw_order();
                self.rebuild_tlas(device)?;
                self.instance_generation += 1;
            }
            for instance in &mut self.instances {
                instance.prev_world = instance.world;
            }
            self.instances_settling = self.instances_dirty;
            self.instances_dirty = false;
        }
        Ok(())
    }

    /// Collects the live instances with their world-space bounding spheres
    /// and groups them into cells of a grid, so that culling can reject a
    /// whole neighborhood at once.
    fn rebuild_draw_order(&mut self) {
        self.draw_order.clear();
        let mut keys = Vec::new();
        for (index, instance) in self.instances.iter().enumerate() {
            if !instance.alive {
                continue;
            }
            let (center, radius) = self.meshes[instance.mesh.0 as usize].bounds;
            let scale = instance.world.x_axis.truncate().length();
            let center = instance.world.transform_point3(center);
            let radius = radius * scale;
            // Anything bigger than a cell (a landscape tile) gets a cell to
            // itself.
            let key = if radius > CELL_SIZE * 0.5 {
                (i32::MAX, i32::MAX, index as u32)
            } else {
                ((center.x / CELL_SIZE).floor() as i32, (center.z / CELL_SIZE).floor() as i32, 0)
            };
            keys.push((key, self.draw_order.len() as u32));
            self.draw_order.push(DrawItem {
                double_sided: self.materials[instance.material.0 as usize].double_sided,
                mesh: instance.mesh.0,
                instance: index as u32,
                center,
                radius,
                scale,
            });
        }
        keys.sort_unstable();
        let sorted: Vec<DrawItem> =
            keys.iter().map(|&(_, item)| self.draw_order[item as usize]).collect();
        self.draw_order = sorted;

        self.cells.clear();
        let mut first = 0;
        while first < keys.len() {
            let count = keys[first..].iter().take_while(|(key, _)| *key == keys[first].0).count();
            let items = &self.draw_order[first..first + count];
            let center = items.iter().map(|item| item.center).sum::<Vec3>() / count as f32;
            let radius = items
                .iter()
                .map(|item| item.center.distance(center) + item.radius)
                .fold(0.0, f32::max);
            let reach = items
                .iter()
                .map(|item| match self.meshes[item.mesh as usize].lods.last() {
                    // The last level dissolves over a band beyond its reach.
                    Some((_, reach)) => reach * item.scale * (1.0 + LOD_FADE),
                    None => f32::INFINITY,
                })
                .fold(0.0, f32::max);
            self.cells.push(DrawCell {
                center,
                radius,
                first: first as u32,
                count: count as u32,
                reach,
            });
            first += count;
        }
    }

    /// Builds this frame's draw list: the instances whose bounding spheres
    /// touch the view frustum, each drawn with the level of detail its
    /// distance from `camera` calls for, grouped into one instanced draw per
    /// mesh and ordered nearest first so that what is in front hides what is
    /// behind before it is shaded.
    pub(crate) fn cull(
        &mut self,
        device: &mut Device,
        view_proj: &Mat4,
        camera: Vec3,
    ) -> Result<()> {
        let planes = frustum_planes(view_proj);
        let outside = |center: Vec3, radius: f32| {
            planes.iter().any(|plane| plane.dot(center.extend(1.0)) < -radius)
        };
        self.buckets.resize_with(self.meshes.len(), Default::default);
        for bucket in self.buckets.iter_mut().flatten() {
            bucket.instances.clear();
            bucket.fades.clear();
            bucket.distance = f32::MAX;
        }
        for cell in &self.cells {
            if outside(cell.center, cell.radius)
                || cell.center.distance(camera) - cell.radius > cell.reach
            {
                continue;
            }
            let range = cell.first as usize..(cell.first + cell.count) as usize;
            for item in &self.draw_order[range] {
                if outside(item.center, item.radius) {
                    continue;
                }
                let distance = item.center.distance(camera);
                let lods = &self.meshes[item.mesh as usize].lods;
                let draws = if lods.is_empty() {
                    [Some((item.mesh, FADE_NONE)), None]
                } else {
                    // Larger copies keep their detail to proportionally
                    // greater distances.
                    lod_draws(lods, item.scale, distance)
                };
                for (mesh, fade) in draws.into_iter().flatten() {
                    let double_sided = match self.meshes[mesh as usize].material {
                        Some(material) => self.materials[material.0 as usize].double_sided,
                        None => item.double_sided,
                    };
                    let bucket = &mut self.buckets[mesh as usize][usize::from(double_sided)];
                    bucket.instances.push(item.instance);
                    bucket.fades.push(fade);
                    bucket.distance = bucket.distance.min((distance - item.radius).max(0.0));
                }
            }
        }

        self.batches.clear();
        self.visible.clear();
        self.fades.clear();
        for (mesh, sides) in self.buckets.iter().enumerate() {
            for (side, bucket) in sides.iter().enumerate() {
                if bucket.instances.is_empty() {
                    continue;
                }
                self.batches.push(DrawBatch {
                    mesh: MeshId(mesh as u32),
                    double_sided: side == 1,
                    first: self.visible.len() as u32,
                    count: bucket.instances.len() as u32,
                    distance: bucket.distance,
                });
                self.visible.extend_from_slice(&bucket.instances);
                self.fades.extend_from_slice(&bucket.fades);
            }
        }
        self.batches.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        if !self.visible.is_empty() {
            self.draw_list.upload(device, bytemuck::cast_slice(&self.visible))?;
            self.fade_list.upload(device, bytemuck::cast_slice(&self.fades))?;
        }
        Ok(())
    }

    /// Rebuilds the top-level acceleration structure from the live instances.
    fn rebuild_tlas(&mut self, device: &mut Device) -> Result<()> {
        let instances: Vec<TlasInstance> = self
            .instances
            .iter()
            .enumerate()
            .filter(|(_, instance)| instance.alive)
            .map(|(index, instance)| TlasInstance {
                transform: rows(&instance.world),
                id: index as u32,
                mask: if Some(instance.material) == self.terrain_material {
                    RAY_MASK_LAND
                } else {
                    RAY_MASK_PROPS
                },
                blas: self.meshes[instance.mesh.0 as usize].blas.expect("checked in add_instance"),
                opaque: self.materials[instance.material.0 as usize].alpha_cutoff.is_none(),
            })
            .collect();
        device.build_tlas(&mut self.tlas, &instances)
    }

    /// Bindless index of the top-level acceleration structure.
    pub(crate) fn tlas_index(&self, device: &Device) -> u32 {
        device.buffer_srv(self.tlas.buffer())
    }

    /// Bindless indices of the instance, mesh and material tables.
    pub(crate) fn table_indices(&self, device: &Device) -> [u32; 3] {
        [
            self.instance_table.srv(device),
            self.mesh_table.srv(device),
            self.material_table.srv(device),
        ]
    }

    /// Bindless index of the buffer of visible instance indices that draws
    /// read. Only meaningful while `batches` is not empty.
    pub(crate) fn draw_list(&self, device: &Device) -> u32 {
        self.draw_list.srv(device)
    }

    /// Bindless index of the buffer, parallel to the draw list, of how far
    /// each draw has dissolved (see [`lod_draws`]). Only meaningful while
    /// `batches` is not empty.
    pub(crate) fn fade_list(&self, device: &Device) -> u32 {
        self.fade_list.srv(device)
    }
}

/// Width of the band beyond each level of detail's reach, as a share of the
/// reach, over which the level dissolves into the next one (or, for the
/// last, into nothing). Both are drawn in the band, the outgoing one keeping
/// the pixels the incoming one leaves out by a dither pattern that changes
/// every frame, which the upscaler's temporal accumulation turns into a
/// smooth blend instead of a sudden switch.
pub(crate) const LOD_FADE: f32 = 0.2;

/// Fade code of a draw that is fully there. Otherwise the low eight bits
/// hold how far through its band the instance is (1 to 254 of 255), and
/// [`FADE_OUT`] says whether this is the level going (which keeps the
/// pixels at or above that threshold) or the one coming (below it). Read by
/// `shaders/geometry/gbuffer.hlsl`.
pub(crate) const FADE_NONE: u32 = 0;
pub(crate) const FADE_OUT: u32 = 0x100;

fn fade_code(t: f32, out: bool) -> u32 {
    let level = (t * 255.0).round().clamp(1.0, 254.0) as u32;
    level | if out { FADE_OUT } else { 0 }
}

/// The meshes to draw an instance placed at `scale` with, `distance`
/// meters from the camera, given its levels of detail (nearest first, with
/// the distance each reaches at scale one), and each one's fade code: one
/// level, two dissolving into each other in the band beyond a level's
/// reach, or none beyond the last level's band.
fn lod_draws(lods: &[(MeshId, f32)], scale: f32, distance: f32) -> [Option<(u32, u32)>; 2] {
    let mut draws = [None, None];
    let mut count = 0;
    let mut previous = 0.0;
    for &(mesh, reach) in lods {
        let reach = reach * scale;
        if distance >= previous && distance < reach * (1.0 + LOD_FADE) {
            let fade = if distance >= reach {
                fade_code((distance - reach) / (reach * LOD_FADE), true)
            } else if distance < previous * (1.0 + LOD_FADE) {
                fade_code((distance - previous) / (previous * LOD_FADE), false)
            } else {
                FADE_NONE
            };
            draws[count] = Some((mesh.0, fade));
            count += 1;
            if count == draws.len() {
                break;
            }
        }
        previous = reach;
    }
    draws
}

/// One live instance, as the culling pass sees it.
#[derive(Clone, Copy)]
struct DrawItem {
    double_sided: bool,
    mesh: u32,
    instance: u32,
    /// World-space bounding sphere.
    center: Vec3,
    radius: f32,
    /// The instance's uniform scale.
    scale: f32,
}

/// Side length in meters of the grid cells instances are grouped into for
/// culling.
const CELL_SIZE: f32 = 96.0;

/// A run of draw items that lie close together, with a sphere around them.
#[derive(Clone, Copy)]
struct DrawCell {
    center: Vec3,
    radius: f32,
    first: u32,
    count: u32,
    /// Beyond this distance from the camera nothing in the cell is drawn.
    reach: f32,
}

/// The visible instances that will be drawn with one mesh.
struct Bucket {
    instances: Vec<u32>,
    /// Each instance's fade code (see [`lod_draws`]).
    fades: Vec<u32>,
    /// Distance from the camera to the nearest of them.
    distance: f32,
}

impl Default for Bucket {
    fn default() -> Self {
        Self { instances: Vec::new(), fades: Vec::new(), distance: f32::MAX }
    }
}

/// The view frustum's left, right, bottom, top and near planes, normalized
/// and facing inward. (The far plane is at infinity.)
fn frustum_planes(view_proj: &Mat4) -> [Vec4; 5] {
    let (x, y, z, w) = (view_proj.row(0), view_proj.row(1), view_proj.row(2), view_proj.row(3));
    // Depth is reversed: the near plane is where clip z equals clip w.
    [w + x, w - x, w + y, w - y, w - z].map(|plane| plane / plane.truncate().length())
}

#[cfg(test)]
mod lod_tests {
    use super::*;

    const LODS: [(MeshId, f32); 3] = [(MeshId(1), 10.0), (MeshId(2), 50.0), (MeshId(3), 1000.0)];

    fn draws(distance: f32) -> Vec<(u32, u32)> {
        lod_draws(&LODS, 1.0, distance).into_iter().flatten().collect()
    }

    #[test]
    fn levels_are_whole_away_from_the_bands() {
        assert_eq!(draws(5.0), [(1, FADE_NONE)]);
        assert_eq!(draws(30.0), [(2, FADE_NONE)]);
        assert_eq!(draws(500.0), [(3, FADE_NONE)]);
        assert!(draws(1300.0).is_empty());
    }

    #[test]
    fn levels_dissolve_into_each_other_beyond_their_reach() {
        // A quarter of the way through the band beyond 10 m: the first
        // level going, the second coming, at the same threshold.
        let both = draws(10.5);
        assert_eq!(both.len(), 2);
        let (going, coming) = (both[0], both[1]);
        assert_eq!((going.0, coming.0), (1, 2));
        assert_eq!(going.1 & 0xff, coming.1 & 0xff);
        assert_eq!(going.1 & FADE_OUT, FADE_OUT);
        assert_eq!(coming.1 & FADE_OUT, 0);
        assert_eq!(going.1 & 0xff, 64);
        // The last level fades out alone.
        let last = draws(1100.0);
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].1, FADE_OUT | 128);
    }

    #[test]
    fn larger_copies_keep_their_detail_farther() {
        assert_eq!(lod_draws(&LODS, 2.0, 15.0), [Some((1, FADE_NONE)), None]);
    }
}
