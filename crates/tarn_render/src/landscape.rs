//! The landscape: a heightfield turned into meshes the rest of the renderer
//! treats like any others, plus the textures its material reads.
//!
//! The ground is cut into square tiles. Each tile is an ordinary mesh with
//! its own acceleration structure, so shadows, reflections and the path
//! tracer all see the same triangles. What the ground looks like is decided
//! per pixel in `shaders/terrain/terrain_material.hlsl`.
//!
//! Far tiles are rasterized from coarser meshes (levels of detail) that use
//! every 2nd, 4th, 8th or 16th sample. Each level is drawn only where its
//! largest error would look smaller than [`LOD_TOLERANCE`], so the switch
//! is not visible. The coarse meshes are built to lie on or above the full
//! one, which matters because rays leave from the rasterized surface: if it
//! were lower than the traced one, the ground would shadow itself. Where
//! tiles of different levels meet, their edges differ slightly; a short
//! wall hanging under each coarse tile's edges (a skirt) hides the cracks.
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

/// Sample spacing of each tile's coarser meshes, finest first.
const LOD_STEPS: [usize; 4] = [2, 4, 8, 16];

/// The largest error a level of detail may show, as an angle seen from the
/// camera, in radians: about two pixels on a screen 1440 pixels tall with a
/// 60 degree field of view. The error is vertical, so it is smaller still
/// on slopes seen from above.
const LOD_TOLERANCE: f32 = 1.6e-3;

/// How much deeper than the largest error a skirt hangs, in meters.
const SKIRT_MARGIN: f32 = 0.25;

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
    /// `Texture2D<float>`: elevation of the rivers and lakes (see
    /// [`water_level_samples`]).
    pub(crate) water_level: u32,
    pub(crate) extent: Vec4,
    pub(crate) params: Vec4,
}

impl LandscapeConstants {
    /// The values for a world without a landscape.
    pub(crate) const NONE: Self = Self {
        heights: u32::MAX,
        masks: u32::MAX,
        layers: u32::MAX,
        water_level: u32::MAX,
        extent: Vec4::ZERO,
        params: Vec4::ZERO,
    };
}

/// The GPU side of a [`Landscape`].
pub(crate) struct LandscapeSystem {
    heights: Handle<Texture>,
    masks: Handle<Texture>,
    layers: Handle<Buffer>,
    water_level: Option<Handle<Texture>>,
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
            TextureUsage::SAMPLED | TextureUsage::UPLOADED,
        ))?;
        device.upload_texture(heights, 0, 0, bytemuck::cast_slice(&landscape.heights))?;
        device.transition_texture(heights, ResourceState::ShaderRead);

        let masks = device.create_texture(&TextureDesc::new_2d(
            "landscape masks",
            n,
            n,
            Format::Rgba8Unorm,
            TextureUsage::SAMPLED | TextureUsage::UPLOADED,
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
        let mut coarse_triangles = 0;
        for z0 in (0..cells).step_by(TILE_CELLS) {
            for x0 in (0..cells).step_by(TILE_CELLS) {
                let mesh = scene.add_mesh(device, &tile_mesh(landscape, x0, z0), true)?;
                // Draw each level while the camera is close enough that the
                // next one's error would show.
                let radius = scene.meshes[mesh.0 as usize].bounds.1;
                let reach = |error: f32| radius + error / LOD_TOLERANCE;
                let mut lods = Vec::with_capacity(LOD_STEPS.len() + 1);
                let mut previous = mesh;
                for step in LOD_STEPS {
                    let (coarse, error) = tile_lod_mesh(landscape, x0, z0, step);
                    coarse_triangles += coarse.triangle_count();
                    let farther = lods.last().map_or(0.0, |&(_, distance)| distance);
                    lods.push((previous, reach(error).max(farther)));
                    previous = scene.add_mesh(device, &coarse, false)?;
                }
                lods.push((previous, f32::INFINITY));
                scene.set_mesh_lods(mesh, &lods);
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
        tracing::debug!(tiles = uploaded, coarse_triangles, "landscape levels of detail");

        let water_level = match water_level_samples(landscape) {
            Some(levels) => {
                let texture = device.create_texture(&TextureDesc::new_2d(
                    "landscape water level",
                    n,
                    n,
                    Format::R32Float,
                    TextureUsage::SAMPLED | TextureUsage::UPLOADED,
                ))?;
                device.upload_texture(texture, 0, 0, bytemuck::cast_slice(&levels))?;
                device.transition_texture(texture, ResourceState::ShaderRead);
                Some(texture)
            }
            None => None,
        };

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
            water_level,
            extent: vec4(
                landscape.world_size * 0.5,
                (n - 1) as f32 / (n as f32 * landscape.world_size),
                landscape.cell_size(),
                1.0,
            ),
            params: vec4(0.0, landscape.tree_line, landscape.canopy_distance, 0.0),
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
            water_level: self.water_level.map_or(u32::MAX, |texture| device.texture_srv(texture)),
            extent: self.extent,
            params: self.params,
        }
    }
}

/// The last sample of the tile whose first sample is `(x0, z0)`.
fn tile_end(landscape: &Landscape, x0: usize, z0: usize) -> (usize, usize) {
    let last = landscape.resolution as usize - 1;
    ((x0 + TILE_CELLS).min(last), (z0 + TILE_CELLS).min(last))
}

/// The vertex at sample `(x, z)`, placed at `height`. Its normal comes from
/// the full-resolution samples around it whatever the level of detail, so
/// that lighting does not change when the level does.
fn terrain_vertex(landscape: &Landscape, x: usize, z: usize, height: f32) -> Vertex {
    let n = landscape.resolution as usize;
    let cell = landscape.cell_size();
    let half = landscape.world_size * 0.5;
    let sample = |x: usize, z: usize| landscape.heights[z * n + x];
    // Slope from the neighbors on either side (one-sided at the edge of the
    // map), so that normals match across tiles.
    let (west, east) = (x.saturating_sub(1), (x + 1).min(n - 1));
    let (north, south) = (z.saturating_sub(1), (z + 1).min(n - 1));
    let slope_x = (sample(east, z) - sample(west, z)) / ((east - west) as f32 * cell);
    let slope_z = (sample(x, south) - sample(x, north)) / ((south - north) as f32 * cell);
    let normal = vec3(-slope_x, 1.0, -slope_z).normalize();
    let tangent = vec3(1.0, slope_x, 0.0).normalize();
    Vertex {
        position: [x as f32 * cell - half, height, z as f32 * cell - half],
        normal: normal.to_array(),
        tangent: [tangent.x, tangent.y, tangent.z, 1.0],
        uv: [x as f32 / (n - 1) as f32, z as f32 / (n - 1) as f32],
    }
}

/// The mesh for the tile whose first sample is `(x0, z0)`, in world space.
fn tile_mesh(landscape: &Landscape, x0: usize, z0: usize) -> MeshData {
    let n = landscape.resolution as usize;
    let (x1, z1) = tile_end(landscape, x0, z0);
    let height = |x: usize, z: usize| landscape.heights[z * n + x];

    let mut mesh = MeshData::default();
    mesh.vertices.reserve((x1 - x0 + 1) * (z1 - z0 + 1));
    for z in z0..=z1 {
        for x in x0..=x1 {
            mesh.vertices.push(terrain_vertex(landscape, x, z, height(x, z)));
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
            let (h00, h10) = (height(xa, za), height(xa + 1, za));
            let (h01, h11) = (height(xa, za + 1), height(xa + 1, za + 1));
            if split_along(h00, h10, h01, h11) {
                mesh.indices.extend([a, a + row, a + row + 1, a, a + row + 1, a + 1]);
            } else {
                mesh.indices.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
            }
        }
    }
    mesh
}

/// Whether a quad with these corner heights (`[x, z]` order: `h00`, `h10`,
/// `h01`, `h11`) is split along the diagonal from `h00` to `h11`, the flatter
/// one, which keeps ridges and gullies from turning into saw teeth.
fn split_along(h00: f32, h10: f32, h01: f32, h11: f32) -> bool {
    (h00 - h11).abs() <= (h10 - h01).abs()
}

/// The height of the two triangles of a quad at `(fx, fz)` in `[0, 1]^2`,
/// split as [`split_along`] says.
fn quad_height(h00: f32, h10: f32, h01: f32, h11: f32, fx: f32, fz: f32) -> f32 {
    if split_along(h00, h10, h01, h11) {
        if fz >= fx {
            h00 + fz * (h01 - h00) + fx * (h11 - h01)
        } else {
            h00 + fx * (h10 - h00) + fz * (h11 - h10)
        }
    } else if fx + fz <= 1.0 {
        h00 + fx * (h10 - h00) + fz * (h01 - h00)
    } else {
        h11 + (1.0 - fx) * (h01 - h11) + (1.0 - fz) * (h10 - h11)
    }
}

/// A coarse mesh of the tile whose first sample is `(x0, z0)`, using every
/// `step`-th sample (and the tile's last), with skirts along the edges it
/// shares with other tiles. Also returns its largest error: how far above
/// the full-resolution surface it lies at worst, in meters.
///
/// Each coarse vertex takes the highest sample within `step` samples of it.
/// Every sample under a coarse triangle is within that distance of all
/// three of its corners, so the triangle passes above (or through) it.
fn tile_lod_mesh(landscape: &Landscape, x0: usize, z0: usize, step: usize) -> (MeshData, f32) {
    let n = landscape.resolution as usize;
    let (x1, z1) = tile_end(landscape, x0, z0);
    let sample = |x: usize, z: usize| landscape.heights[z * n + x];
    let positions = |first: usize, last: usize| {
        let mut list: Vec<usize> = (first..last).step_by(step).collect();
        list.push(last);
        list
    };
    let (xs, zs) = (positions(x0, x1), positions(z0, z1));
    let row = xs.len();
    let peak = |x: usize, z: usize| {
        let mut highest = f32::MIN;
        for wz in z.saturating_sub(step)..=(z + step).min(n - 1) {
            for wx in x.saturating_sub(step)..=(x + step).min(n - 1) {
                highest = highest.max(sample(wx, wz));
            }
        }
        highest
    };

    let mut mesh = MeshData::default();
    let mut grid = Vec::with_capacity(row * zs.len());
    for &z in &zs {
        for &x in &xs {
            let height = peak(x, z);
            grid.push(height);
            mesh.vertices.push(terrain_vertex(landscape, x, z, height));
        }
    }
    let corners = |i: usize, j: usize| {
        let a = j * row + i;
        (grid[a], grid[a + 1], grid[a + row], grid[a + row + 1])
    };
    for j in 0..zs.len() - 1 {
        for i in 0..row - 1 {
            let a = (j * row + i) as u32;
            let r = row as u32;
            let (h00, h10, h01, h11) = corners(i, j);
            if split_along(h00, h10, h01, h11) {
                mesh.indices.extend([a, a + r, a + r + 1, a, a + r + 1, a + 1]);
            } else {
                mesh.indices.extend([a, a + r, a + 1, a + 1, a + r, a + r + 1]);
            }
        }
    }

    // The error: how far the coarse surface lies above each sample.
    let mut error = 0.0_f32;
    let mut j = 0;
    for z in z0..=z1 {
        while j + 2 < zs.len() && z >= zs[j + 1] {
            j += 1;
        }
        let fz = (z - zs[j]) as f32 / (zs[j + 1] - zs[j]) as f32;
        let mut i = 0;
        for x in x0..=x1 {
            while i + 2 < row && x >= xs[i + 1] {
                i += 1;
            }
            let fx = (x - xs[i]) as f32 / (xs[i + 1] - xs[i]) as f32;
            let (h00, h10, h01, h11) = corners(i, j);
            let coarse = quad_height(h00, h10, h01, h11, fx, fz);
            error = error.max(coarse - sample(x, z));
        }
    }

    // Skirts, except along the edge of the map, where nothing meets them.
    let depth = error + SKIRT_MARGIN;
    let last_row = (zs.len() - 1) * row;
    let edges: [(bool, Vec<usize>, Vec3); 4] = [
        (z0 > 0, (0..row).collect(), Vec3::NEG_Z),
        (z1 < n - 1, (0..row).map(|i| last_row + i).collect(), Vec3::Z),
        (x0 > 0, (0..zs.len()).map(|j| j * row).collect(), Vec3::NEG_X),
        (x1 < n - 1, (0..zs.len()).map(|j| j * row + row - 1).collect(), Vec3::X),
    ];
    for (shared, top, outward) in edges {
        if shared {
            add_skirt(&mut mesh, &top, outward, depth);
        }
    }
    (mesh, error)
}

/// Hangs a wall `depth` meters deep under the vertices `top` (in order along
/// an edge), facing `outward`.
fn add_skirt(mesh: &mut MeshData, top: &[usize], outward: Vec3, depth: f32) {
    let first = mesh.vertices.len();
    for &index in top {
        let mut vertex = mesh.vertices[index];
        vertex.position[1] -= depth;
        mesh.vertices.push(vertex);
    }
    let position = |index: u32| Vec3::from(mesh.vertices[index as usize].position);
    let mut triangles = Vec::with_capacity((top.len() - 1) * 6);
    for k in 0..top.len() - 1 {
        let (a, b) = (top[k] as u32, top[k + 1] as u32);
        let (c, d) = ((first + k) as u32, (first + k + 1) as u32);
        for [p, q, r] in [[a, b, d], [a, d, c]] {
            let facing = (position(q) - position(p)).cross(position(r) - position(p));
            triangles.extend(if facing.dot(outward) >= 0.0 { [p, q, r] } else { [p, r, q] });
        }
    }
    mesh.indices.extend(triangles);
}

/// How many samples beyond the water's edge its mesh extends, so that the
/// surface runs into the banks instead of stopping short of them.
const WATER_MARGIN: usize = 2;

/// Below this elevation above the sea a river's surface starts to dip, so
/// that at its mouth it slides under the sea instead of lying on it.
const MOUTH_BLEND: f32 = 0.5;

/// Elevation stored where there is no river or lake, far below any ground.
const NO_WATER: f32 = -1.0e4;

/// Water levels further apart than this across one cell are a waterfall's
/// top and bottom, not one surface: the water mesh and its margin do not
/// bridge them (the waterfall is drawn on its own).
const STEP: f32 = 2.5;

/// The water's elevation and velocity at every sample, spread outward by
/// [`WATER_MARGIN`] samples into the banks (non-finite elevation where
/// there is still no water).
fn spread_water(landscape: &Landscape) -> Option<(Vec<f32>, Vec<[f32; 2]>)> {
    let water = landscape.water.as_ref()?;
    let n = landscape.resolution as usize;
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
                let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
                for nz in z.saturating_sub(1)..=(z + 1).min(n - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(n - 1) {
                        let neighbor = nz * n + nx;
                        if previous[neighbor].is_finite() {
                            sum += previous[neighbor];
                            sum_flow += Vec2::from(previous_flow[neighbor]);
                            count += 1.0;
                            low = low.min(previous[neighbor]);
                            high = high.max(previous[neighbor]);
                        }
                    }
                }
                // Never out over a drop: below a waterfall's lip the ground
                // falls away, and water spread there would hang in the air
                // (and the cliff under it would be shaded as under water).
                let level = sum / count;
                if count > 0.0 && high - low <= STEP && landscape.heights[index] > level - STEP {
                    surface[index] = level;
                    flow[index] = (sum_flow / count).to_array();
                }
            }
        }
    }
    Some((surface, flow))
}

/// How far below its true level a river's surface is drawn where it meets
/// the sea (see [`MOUTH_BLEND`]).
fn mouth_dip(level: f32) -> f32 {
    (MOUTH_BLEND - level).clamp(0.0, MOUTH_BLEND)
}

/// The elevation of the rivers' and lakes' surface at every sample, as
/// drawn, and [`NO_WATER`] away from them, for shaders that need to know
/// whether a point is under water (caustics, the view from under water).
/// The margin around the water keeps bilinear filtering at the banks from
/// mixing in [`NO_WATER`]; the banks there are above the surface anyway, and
/// the margin stops where the ground drops away (at a waterfall's lip).
fn water_level_samples(landscape: &Landscape) -> Option<Vec<f32>> {
    let (surface, _) = spread_water(landscape)?;
    if !surface.iter().any(|level| level.is_finite()) {
        return None;
    }
    Some(
        surface
            .iter()
            .map(|&level| if level.is_finite() { level - mouth_dip(level) } else { NO_WATER })
            .collect(),
    )
}

/// Builds the mesh of the rivers and lakes: one vertex per wet sample (and
/// a margin around them) at the water's elevation.
fn inland_water_mesh(landscape: &Landscape) -> Option<(Vec<WaterVertex>, Vec<u32>)> {
    let (surface, flow) = spread_water(landscape)?;
    let n = landscape.resolution as usize;
    let cell = landscape.cell_size();
    let half = landscape.world_size * 0.5;

    let mut slots = vec![u32::MAX; n * n];
    let mut vertices = Vec::new();
    for index in 0..n * n {
        if !surface[index].is_finite() {
            continue;
        }
        let (x, z) = (index % n, index / n);
        let level = surface[index];
        // Near sea level, sink toward half a meter under it.
        let dip = mouth_dip(level);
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
            let corners = [corner, corner + n, corner + 1, corner + n + 1];
            let quad = corners.map(|index| slots[index]);
            if quad.contains(&u32::MAX) {
                continue;
            }
            let levels = corners.map(|index| surface[index]);
            let low = levels.iter().copied().fold(f32::INFINITY, f32::min);
            let high = levels.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            if high - low > STEP {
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
        let levels = water_level_samples(&landscape).expect("there is water");
        assert_eq!(levels.iter().filter(|&&level| level == 50.0).count(), 8 * 8);
        assert_eq!(levels.iter().filter(|&&level| level == NO_WATER).count(), samples - 8 * 8);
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

    /// A bumpy landscape: hashed noise on top of a ramp.
    fn rough_landscape(resolution: u32) -> Landscape {
        let mut landscape = test_landscape(resolution);
        let n = resolution as usize;
        for (index, height) in landscape.heights.iter_mut().enumerate() {
            let hash = (index as u32).wrapping_mul(2_654_435_761) >> 16;
            *height = (index % n) as f32 * 0.5 + (hash % 1000) as f32 * 0.01;
        }
        landscape
    }

    #[test]
    fn coarse_tiles_lie_on_or_above_the_full_surface() {
        let landscape = rough_landscape(200);
        let n = 200;
        let cell = landscape.cell_size();
        let half = landscape.world_size * 0.5;
        // An inner tile (skirts on every side) and one at the map's corner.
        for (x0, z0) in [(128, 0), (0, 128)] {
            for step in LOD_STEPS {
                let (mesh, error) = tile_lod_mesh(&landscape, x0, z0, step);
                assert!(error > 0.0);
                let (x1, z1) = tile_end(&landscape, x0, z0);
                let mut worst = 0.0_f32;
                for z in z0..=z1 {
                    for x in x0..=x1 {
                        let point = vec2(x as f32 * cell - half, z as f32 * cell - half);
                        let surface = surface_height(&mesh, point).expect("the tile covers it");
                        let above = surface - landscape.heights[z * n + x];
                        assert!(above >= -1e-3, "step {step}: {above} at ({x}, {z})");
                        worst = worst.max(above);
                    }
                }
                assert!((worst - error).abs() < 1e-3, "step {step}: {worst} vs {error}");
            }
        }
    }

    /// The highest triangle of `mesh` above `point` (in xz), ignoring
    /// vertical ones (skirts).
    fn surface_height(mesh: &MeshData, point: Vec2) -> Option<f32> {
        let mut best: Option<f32> = None;
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| Vec3::from(mesh.vertices[i as usize].position));
            let area = (b.x - a.x) * (c.z - a.z) - (c.x - a.x) * (b.z - a.z);
            if area.abs() < 1e-6 {
                continue;
            }
            let u = ((point.x - a.x) * (c.z - a.z) - (c.x - a.x) * (point.y - a.z)) / area;
            let v = ((b.x - a.x) * (point.y - a.z) - (point.x - a.x) * (b.z - a.z)) / area;
            if u >= -1e-4 && v >= -1e-4 && u + v <= 1.0 + 1e-4 {
                let height = a.y + u * (b.y - a.y) + v * (c.y - a.y);
                best = Some(best.map_or(height, |best| best.max(height)));
            }
        }
        best
    }

    #[test]
    fn skirts_hang_from_shared_edges_and_face_out() {
        let landscape = rough_landscape(200);
        let (mesh, error) = tile_lod_mesh(&landscape, 128, 0, 4);
        let (x1, z1) = tile_end(&landscape, 128, 0);
        // Grid vertices, then one skirt along the west and south edges (the
        // north and east ones are on the map's edge).
        let (columns, rows) = ((x1 - 128) / 4 + 2, z1 / 4 + 1);
        assert_eq!(mesh.vertices.len(), columns * rows + columns + rows);
        let grid = columns * rows;
        for triangle in mesh.indices.as_chunks::<3>().0 {
            if triangle.iter().all(|&i| (i as usize) < grid) {
                continue;
            }
            let [a, b, c] = triangle.map(|i| Vec3::from(mesh.vertices[i as usize].position));
            let facing = (b - a).cross(c - a);
            assert!(facing.y.abs() < 1e-3 * facing.length());
            // Away from the tile's middle.
            let middle = Vec3::from(mesh.vertices[grid / 2].position);
            assert!(facing.dot((a + b + c) / 3.0 - middle) > 0.0);
        }
        let lowest = mesh.vertices[grid..].iter().map(|v| v.position[1]).fold(f32::MAX, f32::min);
        let edge = mesh.vertices[..grid].iter().map(|v| v.position[1]).fold(f32::MAX, f32::min);
        assert!(edge - lowest >= error + SKIRT_MARGIN - 1e-3);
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
