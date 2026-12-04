//! The landscape: a heightfield turned into meshes the rest of the renderer
//! treats like any others, plus the textures its material reads.
//!
//! The ground is cut into square tiles. Each tile is an ordinary mesh with
//! its own acceleration structure, so rasterization, shadows, reflections and
//! the path tracer all see the same triangles. What the ground looks like is
//! decided per pixel in `shaders/terrain/terrain_material.hlsl`.
//!
//! Design: `docs/design/08-terrain.md`.

use bytemuck::{Pod, Zeroable};
use tarn_core::math::*;
use tarn_core::{Error, Handle, Result};
use tarn_rhi::*;
use tarn_scene::*;

use crate::scene::GpuScene;

/// Quads along each side of a tile. Smaller tiles cull more precisely;
/// larger ones mean fewer draws and acceleration structures.
const TILE_CELLS: usize = 128;

/// Mirrors `GroundLayer` in `shaders/terrain/terrain_material.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LayerInfo {
    near_albedo: u32,
    near_normal: u32,
    near_arm: u32,
    near_scale: f32,
    far_albedo: u32,
    far_normal: u32,
    far_arm: u32,
    far_scale: f32,
    tint: [f32; 3],
    _pad: f32,
}

/// One vertex of the river and lake surface. Mirrors `WaterVertex` in
/// `shaders/water/inland_surface.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct WaterVertex {
    position: [f32; 3],
    depth: f32,
    flow: [f32; 2],
    _pad: [f32; 2],
}

/// The surface of the landscape's rivers and lakes, ready to draw.
#[derive(Clone, Copy)]
pub(crate) struct InlandWaterMesh {
    pub(crate) vertices: Handle<Buffer>,
    pub(crate) indices: Handle<Buffer>,
    pub(crate) index_count: u32,
}

/// What the frame constants need to know about the landscape.
#[derive(Clone, Copy)]
pub(crate) struct LandscapeConstants {
    pub(crate) heights: u32,
    pub(crate) masks: u32,
    pub(crate) layers: u32,
    pub(crate) extent: Vec4,
    pub(crate) params: Vec4,
}

impl LandscapeConstants {
    /// The values for a world without a landscape.
    pub(crate) const NONE: Self = Self {
        heights: u32::MAX,
        masks: u32::MAX,
        layers: u32::MAX,
        extent: Vec4::ZERO,
        params: Vec4::ZERO,
    };
}

/// The GPU side of a [`Landscape`].
pub(crate) struct LandscapeSystem {
    heights: Handle<Texture>,
    masks: Handle<Texture>,
    layers: Handle<Buffer>,
    extent: Vec4,
    params: Vec4,
    water: Option<InlandWaterMesh>,
}

impl LandscapeSystem {
    /// Uploads a landscape: its textures, and one mesh instance per tile
    /// added to `scene`.
    pub(crate) fn new(
        device: &mut Device,
        scene: &mut GpuScene,
        landscape: &Landscape,
    ) -> Result<Self> {
        if !landscape.is_consistent() {
            return Err(Error::Asset(
                "a landscape needs one height and one mask entry per sample".into(),
            ));
        }
        let n = landscape.resolution;

        let heights = device.create_texture(&TextureDesc::new_2d(
            "landscape heights",
            n,
            n,
            Format::R32Float,
            TextureUsage::SAMPLED,
        ))?;
        device.upload_texture(heights, 0, 0, bytemuck::cast_slice(&landscape.heights))?;
        device.transition_texture(heights, ResourceState::ShaderRead);

        let masks = device.create_texture(&TextureDesc::new_2d(
            "landscape masks",
            n,
            n,
            Format::Rgba8Unorm,
            TextureUsage::SAMPLED,
        ))?;
        device.upload_texture(masks, 0, 0, bytemuck::cast_slice(&landscape.masks))?;
        device.transition_texture(masks, ResourceState::ShaderRead);

        let table: Vec<LayerInfo> = landscape
            .layers
            .iter()
            .map(|layer| LayerInfo {
                near_albedo: scene.texture_srv(device, layer.near.albedo),
                near_normal: scene.texture_srv(device, layer.near.normal),
                near_arm: scene.texture_srv(device, layer.near.arm),
                near_scale: 1.0 / layer.near.tile_size.max(0.01),
                far_albedo: scene.texture_srv(device, layer.far.albedo),
                far_normal: scene.texture_srv(device, layer.far.normal),
                far_arm: scene.texture_srv(device, layer.far.arm),
                far_scale: 1.0 / layer.far.tile_size.max(0.01),
                tint: layer.tint,
                _pad: 0.0,
            })
            .collect();
        let layers = device.create_buffer_with_data(
            &BufferDesc::structured(
                "landscape layers",
                table.len() as u64,
                size_of::<LayerInfo>() as u32,
                BufferUsage::SHADER_READ,
            ),
            bytemuck::cast_slice(&table),
        )?;
        device.transition_buffer(layers, ResourceState::ShaderRead);

        // The ground itself.
        let material = scene.add_terrain_material();
        let cells = n as usize - 1;
        let mut uploaded = 0;
        for z0 in (0..cells).step_by(TILE_CELLS) {
            for x0 in (0..cells).step_by(TILE_CELLS) {
                let mesh = scene.add_mesh(device, &tile_mesh(landscape, x0, z0), true)?;
                scene.add_instance(mesh, material, Mat4::IDENTITY);
                uploaded += 1;
                // Send what has been recorded so far, so that the memory
                // used for uploading does not pile up.
                if uploaded % 16 == 0 {
                    device.flush()?;
                }
            }
        }
        device.flush()?;

        let water = match inland_water_mesh(landscape) {
            Some((vertices, indices)) => {
                let vertex_buffer = device.create_buffer_with_data(
                    &BufferDesc::structured(
                        "inland water vertices",
                        vertices.len() as u64,
                        size_of::<WaterVertex>() as u32,
                        BufferUsage::SHADER_READ,
                    ),
                    bytemuck::cast_slice(&vertices),
                )?;
                let index_buffer = device.create_buffer_with_data(
                    &BufferDesc::raw(
                        "inland water indices",
                        indices.len() as u64 * 4,
                        BufferUsage::INDEX,
                    ),
                    bytemuck::cast_slice(&indices),
                )?;
                device.transition_buffer(vertex_buffer, ResourceState::ShaderRead);
                device.transition_buffer(index_buffer, ResourceState::IndexBuffer);
                Some(InlandWaterMesh {
                    vertices: vertex_buffer,
                    indices: index_buffer,
                    index_count: indices.len() as u32,
                })
            }
            None => None,
        };

        Ok(Self {
            water,
            heights,
            masks,
            layers,
            extent: vec4(
                landscape.world_size * 0.5,
                (n - 1) as f32 / (n as f32 * landscape.world_size),
                landscape.cell_size(),
                1.0,
            ),
            params: vec4(landscape.snow_line, landscape.tree_line, landscape.canopy_distance, 0.0),
        })
    }

    /// The surface of the rivers and lakes, if the landscape has any.
    pub(crate) fn water(&self) -> Option<InlandWaterMesh> {
        self.water
    }

    /// The landscape's part of the frame constants.
    pub(crate) fn constants(&self, device: &Device) -> LandscapeConstants {
        LandscapeConstants {
            heights: device.texture_srv(self.heights),
            masks: device.texture_srv(self.masks),
            layers: device.buffer_srv(self.layers),
            extent: self.extent,
            params: self.params,
        }
    }
}

/// The mesh for the tile whose first sample is `(x0, z0)`, in world space.
fn tile_mesh(landscape: &Landscape, x0: usize, z0: usize) -> MeshData {
    let n = landscape.resolution as usize;
    let cell = landscape.cell_size();
    let half = landscape.world_size * 0.5;
    let (x1, z1) = ((x0 + TILE_CELLS).min(n - 1), (z0 + TILE_CELLS).min(n - 1));
    let height = |x: usize, z: usize| landscape.heights[z * n + x];

    let mut mesh = MeshData::default();
    mesh.vertices.reserve((x1 - x0 + 1) * (z1 - z0 + 1));
    for z in z0..=z1 {
        for x in x0..=x1 {
            // Slope from the neighbors on either side (one-sided at the
            // edge of the map), so that normals match across tiles.
            let (west, east) = (x.saturating_sub(1), (x + 1).min(n - 1));
            let (north, south) = (z.saturating_sub(1), (z + 1).min(n - 1));
            let slope_x = (height(east, z) - height(west, z)) / ((east - west) as f32 * cell);
            let slope_z = (height(x, south) - height(x, north)) / ((south - north) as f32 * cell);
            let normal = vec3(-slope_x, 1.0, -slope_z).normalize();
            let tangent = vec3(1.0, slope_x, 0.0).normalize();
            mesh.vertices.push(Vertex {
                position: [x as f32 * cell - half, height(x, z), z as f32 * cell - half],
                normal: normal.to_array(),
                tangent: [tangent.x, tangent.y, tangent.z, 1.0],
                uv: [x as f32 / (n - 1) as f32, z as f32 / (n - 1) as f32],
            });
        }
    }
    let row = (x1 - x0 + 1) as u32;
    mesh.indices.reserve((x1 - x0) * (z1 - z0) * 6);
    for z in 0..(z1 - z0) as u32 {
        for x in 0..(x1 - x0) as u32 {
            let a = z * row + x;
            // Split each quad along the diagonal that is flatter, which keeps
            // ridges and gullies from turning into saw teeth.
            let (xa, za) = (x0 + x as usize, z0 + z as usize);
            let along = (height(xa, za) - height(xa + 1, za + 1)).abs();
            let across = (height(xa + 1, za) - height(xa, za + 1)).abs();
            if along <= across {
                mesh.indices.extend([a, a + row, a + row + 1, a, a + row + 1, a + 1]);
            } else {
                mesh.indices.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
            }
        }
    }
    mesh
}

/// How many samples beyond the water's edge its mesh extends, so that the
/// surface runs into the banks instead of stopping short of them.
const WATER_MARGIN: usize = 2;

/// Below this elevation above the sea a river's surface starts to dip, so
/// that at its mouth it slides under the sea instead of lying on it.
const MOUTH_BLEND: f32 = 0.5;

/// Builds the mesh of the rivers and lakes: one vertex per wet sample (and
/// a margin around them) at the water's elevation.
fn inland_water_mesh(landscape: &Landscape) -> Option<(Vec<WaterVertex>, Vec<u32>)> {
    let water = landscape.water.as_ref()?;
    let n = landscape.resolution as usize;
    let cell = landscape.cell_size();
    let half = landscape.world_size * 0.5;

    // Spread the water's elevation and velocity outward into the banks.
    let mut surface = water.surface.clone();
    let mut flow = water.flow.clone();
    for _ in 0..WATER_MARGIN {
        let (previous, previous_flow) = (surface.clone(), flow.clone());
        for z in 0..n {
            for x in 0..n {
                let index = z * n + x;
                if previous[index].is_finite() {
                    continue;
                }
                let (mut sum, mut sum_flow, mut count) = (0.0, Vec2::ZERO, 0.0);
                for nz in z.saturating_sub(1)..=(z + 1).min(n - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(n - 1) {
                        let neighbor = nz * n + nx;
                        if previous[neighbor].is_finite() {
                            sum += previous[neighbor];
                            sum_flow += Vec2::from(previous_flow[neighbor]);
                            count += 1.0;
                        }
                    }
                }
                if count > 0.0 {
                    surface[index] = sum / count;
                    flow[index] = (sum_flow / count).to_array();
                }
            }
        }
    }

    let mut slots = vec![u32::MAX; n * n];
    let mut vertices = Vec::new();
    for index in 0..n * n {
        if !surface[index].is_finite() {
            continue;
        }
        let (x, z) = (index % n, index / n);
        let level = surface[index];
        // Near sea level, sink toward half a meter under it.
        let dip = (MOUTH_BLEND - level).clamp(0.0, MOUTH_BLEND);
        slots[index] = vertices.len() as u32;
        vertices.push(WaterVertex {
            position: [x as f32 * cell - half, level - dip, z as f32 * cell - half],
            depth: (level - landscape.heights[index]).max(0.0),
            flow: flow[index],
            _pad: [0.0; 2],
        });
    }
    if vertices.is_empty() {
        return None;
    }

    let mut indices = Vec::new();
    for z in 0..n - 1 {
        for x in 0..n - 1 {
            let corner = z * n + x;
            let quad = [corner, corner + n, corner + 1, corner + n + 1].map(|index| slots[index]);
            if quad.contains(&u32::MAX) {
                continue;
            }
            let [a, b, c, d] = quad;
            indices.extend([a, b, c, c, b, d]);
        }
    }
    (!indices.is_empty()).then_some((vertices, indices))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_mesh_covers_the_water_and_a_margin() {
        let mut landscape = test_landscape(32);
        assert!(inland_water_mesh(&landscape).is_none());
        let samples = 32 * 32;
        let mut surface = vec![f32::NEG_INFINITY; samples];
        // A pond of 4 x 4 samples, 50 meters up.
        for z in 10..14 {
            for x in 10..14 {
                surface[z * 32 + x] = 50.0;
            }
        }
        landscape.heights = vec![49.0; samples];
        landscape.water = Some(InlandWater { surface, flow: vec![[1.0, 0.0]; samples] });
        let (vertices, indices) = inland_water_mesh(&landscape).expect("there is water");
        // The pond plus a margin of two samples on every side.
        assert_eq!(vertices.len(), 8 * 8);
        assert_eq!(indices.len(), 7 * 7 * 6);
        assert!(vertices.iter().all(|vertex| vertex.position[1] == 50.0 && vertex.depth == 1.0));
        for triangle in indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(vertices[triangle[i] as usize].position));
            assert!((b - a).cross(c - a).y > 0.0);
        }
    }

    fn test_landscape(resolution: u32) -> Landscape {
        let textures = GroundTextures {
            albedo: TextureId(0),
            normal: TextureId(0),
            arm: TextureId(0),
            tile_size: 2.0,
        };
        let samples = (resolution * resolution) as usize;
        Landscape {
            resolution,
            world_size: 1000.0,
            heights: (0..samples).map(|i| (i % resolution as usize) as f32).collect(),
            masks: vec![[0; 4]; samples],
            layers: [GroundLayer { near: textures, far: textures, tint: [1.0; 3] }; GROUND_KINDS],
            snow_line: 900.0,
            tree_line: 500.0,
            canopy_distance: 0.0,
            water: None,
        }
    }

    #[test]
    fn tiles_cover_the_map_without_gaps() {
        let landscape = test_landscape(200);
        let cells = 199;
        let mut triangles = 0;
        for z0 in (0..cells).step_by(TILE_CELLS) {
            for x0 in (0..cells).step_by(TILE_CELLS) {
                let mesh = tile_mesh(&landscape, x0, z0);
                triangles += mesh.triangle_count();
                assert!(mesh.indices.iter().all(|&i| (i as usize) < mesh.vertices.len()));
            }
        }
        assert_eq!(triangles, cells * cells * 2);
    }

    #[test]
    fn tile_triangles_face_up() {
        let landscape = test_landscape(64);
        let mesh = tile_mesh(&landscape, 0, 0);
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] =
                [0, 1, 2].map(|i| Vec3::from(mesh.vertices[triangle[i] as usize].position));
            assert!((b - a).cross(c - a).y > 0.0);
        }
        // The slope is one meter up per sample to the east.
        let normal = Vec3::from(mesh.vertices[70].normal);
        assert!(normal.x < 0.0 && normal.y > 0.0 && normal.z.abs() < 1e-5);
    }
}
