//! The finished landscape, [`Terrain`]: the generation pipeline that builds
//! it and the queries that read it.

use crate::desc::{SEA_LEVEL, TerrainDesc};
use crate::grid::{Grid, upsample};
use crate::falls::Waterfall;
use crate::lake::Lake;
use crate::lava::{LavaFlow, Vent};
use crate::masks::{self, MaskInputs};
use crate::river::River;
use crate::shape::Layout;
use crate::{erosion, fluvial, glacial, hydrology};
use glam::Vec3;

/// A generated landscape: ground heights, inland water and material masks
/// on a square grid, plus the rivers and lakes as shapes.
///
/// # Grid layout
///
/// Every `Vec` field holds `resolution * resolution` values in row-major
/// order: the value for sample `(ix, iz)` is at index `iz * resolution + ix`.
/// That sample sits at world position
///
/// ```text
/// x = (ix / (resolution - 1) - 0.5) * world_size
/// z = (iz / (resolution - 1) - 0.5) * world_size
/// ```
///
/// so the world origin is the center of the map, `+x` is east, `+z` is
/// south and `+y` is up. Heights are meters above sea level
/// ([`SEA_LEVEL`], zero).
///
/// # Water
///
/// The sea is not stored: wherever the ground is below sea level there is
/// ocean, and the renderer draws it as one plane. Rivers and lakes are
/// stored in [`water_surface`](Self::water_surface).
#[derive(Clone, Debug, PartialEq)]
pub struct Terrain {
    /// The description this terrain was generated from, with every field
    /// clamped to the range the generator supports.
    pub desc: TerrainDesc,
    /// Ground height in meters above sea level. Under rivers and lakes
    /// this is the bed, not the water surface.
    pub heights: Vec<f32>,
    /// Elevation of the inland water surface (rivers and lakes) in meters,
    /// or [`f32::NEG_INFINITY`] where there is none. Wherever it is finite
    /// it is above the ground. The ocean is not included.
    pub water_surface: Vec<f32>,
    /// Velocity of the inland water surface in meters per second, as
    /// `[x, z]`. Along rivers it follows the channel at 0.3 to 3 m/s,
    /// fastest in mid-stream and on steep reaches. It is nearly zero on
    /// lakes and exactly zero where there is no inland water.
    pub water_flow: Vec<[f32; 2]>,
    /// How damp the ground is, from 0 (dry) to 1 (soaked or under water):
    /// river banks, lake shores, wet sand and gullies that collect runoff.
    /// For blending in darker, glossier or mossier materials.
    pub wetness: Vec<f32>,
    /// How much of the ground is deposited loose material instead of
    /// bedrock, from 0 to 1: valley floors and flood plains, scree under
    /// cliffs, river and lake beds, beaches. Level stretches of sea floor
    /// count as sediment too. For blending in gravel, sand and soil.
    pub sediment: Vec<f32>,
    /// Area of land draining through each sample, in square meters ("flow
    /// accumulation"). Small on ridges, huge along rivers. Zero in the sea.
    pub flow_accumulation: Vec<f32>,
    /// Horizontal distance to the nearest shoreline of any water (sea, lake
    /// or river) in meters: positive on dry land, negative under water.
    pub shore_distance: Vec<f32>,
    /// Center lines of the rivers. The first is the main river, running
    /// from its source through the lake to the sea; the rest are its
    /// tributaries. Empty if the map has no land draining to the sea.
    pub rivers: Vec<River>,
    /// The lakes. Each has one level surface.
    pub lakes: Vec<Lake>,
    /// Waterfalls and cascades, where rivers leave a cliff. Only the
    /// volcanic landform has them: the coastal one starts its rivers below
    /// their steep headwaters. Each sits between the end of one river in
    /// [`rivers`](Self::rivers) and the start of another, or the sea.
    pub waterfalls: Vec<Waterfall>,
    /// Lava lakes in active craters (the volcanic landform's young cone).
    pub vents: Vec<Vent>,
    /// Lava running from the vents to the sea, in channels cut into
    /// [`heights`](Self::heights).
    pub lava_flows: Vec<LavaFlow>,
}

impl Terrain {
    /// Generates a landscape. Deterministic: the same description always
    /// gives exactly the same result.
    ///
    /// Takes around ten seconds at the default resolution of 2048 with
    /// optimizations on, on a desktop processor. Use [`Terrain::save`] and
    /// [`Terrain::load`] to avoid paying that on every run.
    pub fn generate(desc: &TerrainDesc) -> Terrain {
        Self::generate_with_progress(desc, &mut |_| {})
    }

    /// Like [`Terrain::generate`], and calls `progress` with a short name
    /// each time a new stage starts, for loading screens and logs.
    pub fn generate_with_progress(desc: &TerrainDesc, progress: &mut dyn FnMut(&str)) -> Terrain {
        let desc = desc.sanitized();
        let n = desc.resolution as usize;
        let world = desc.world_size;
        let layout = Layout::new(&desc);

        // Stages 1 and 2 run on coarser grids first: a river system spans
        // the whole map, and a coarse grid lets erosion reach across it in
        // few passes. Each finer grid then adds detail and sharpens it.
        let coarse = n.min(256);
        let passes = desc.fluvial_iterations;
        let polish = passes / 5;

        // On the coarsest grid the land starts flat at sea level and is
        // raised toward the base landform while rivers cut into it. The
        // grid is coarse enough that many passes are cheap, which is what
        // lets valleys eat their way back into the heart of the range.
        progress("base landform");
        let mut grid = Grid::new(coarse, world);
        let base = layout.base_heights(grid);
        let growth = (UPLIFT_PASSES_PER_ITERATION * passes).max(1) as f32;
        let uplift: Vec<f32> = base.iter().map(|&h| h.max(SEA_LEVEL) / growth).collect();
        let mut heights: Vec<f32> = base.iter().map(|&h| h.min(SEA_LEVEL)).collect();
        progress("fluvial erosion");
        let talus = layout.talus_map(grid, &base, desc.talus_angle);
        fluvial::erode(&mut heights, Some(&uplift), grid, &talus, growth as u32);
        let ela = desc.glacier_line * desc.max_height;
        // Each finer grid adds detail, lets rivers sharpen it, and (on the
        // first two) lets glaciers rework the high ground.
        for (step, size) in [512usize, 1024].into_iter().enumerate() {
            if grid.n >= n.min(size) {
                break;
            }
            heights = refine(&layout, &heights, grid, n.min(size));
            grid = Grid::new(n.min(size), world);
            let talus = layout.talus_map(grid, &heights, desc.talus_angle);
            fluvial::erode(&mut heights, None, grid, &talus, polish);
            if step == 0 {
                progress("glacial erosion");
                glacial::carve(&mut heights, grid, ela, desc.glaciation, 5);
            }
        }
        if grid.n != n {
            heights = refine(&layout, &heights, grid, n);
            grid = Grid::new(n, world);
        }

        // Stages 3 and 4 at full resolution.
        progress("thermal erosion");
        let talus = layout.talus_map(grid, &heights, desc.talus_angle);
        let mut scree = vec![0.0f32; grid.len()];
        let mut deposit = vec![0.0f32; grid.len()];
        let first_half = desc.thermal_iterations * 3 / 4;
        erosion::thermal(&mut heights, grid, &talus, first_half, Some(&mut scree));
        progress("hydraulic erosion");
        erosion::hydraulic(&mut heights, grid, desc.seed, desc.erosion_droplets, &mut deposit);
        erosion::soften(&mut heights, grid, 0.3);
        progress("thermal erosion");
        let second_half = desc.thermal_iterations - first_half;
        erosion::thermal(&mut heights, grid, &talus, second_half, Some(&mut scree));
        layout.reshape(&mut heights, grid);
        layout.add_outcrops(&mut heights, grid);
        fit_relief(&mut heights, desc.max_height);
        sink_edges(&mut heights, grid);

        progress("hydrology");
        let crater = layout.volcano.as_ref().map(|volcano| {
            (volcano.cone * layout.scale, crate::volcano::CRATER_RADIUS)
        });
        let water = hydrology::build(&mut heights, grid, &desc, crater);

        progress("surface masks");
        let masks = masks::build(
            grid,
            &MaskInputs {
                heights: &heights,
                water_surface: &water.water_surface,
                flow_accumulation: &water.flow_accumulation,
                deposit: &deposit,
                scree: &scree,
            },
        );
        Terrain {
            desc,
            heights,
            water_surface: water.water_surface,
            water_flow: water.water_flow,
            wetness: masks.wetness,
            sediment: masks.sediment,
            flow_accumulation: water.flow_accumulation,
            shore_distance: masks.shore_distance,
            rivers: water.rivers,
            lakes: water.lakes,
            waterfalls: water.waterfalls,
            vents: water.vents,
            lava_flows: water.lava_flows,
        }
    }

    /// The sample grid of this terrain.
    pub(crate) fn grid(&self) -> Grid {
        Grid::new(self.desc.resolution as usize, self.desc.world_size)
    }

    /// Ground height in meters at a world position, interpolated bilinearly
    /// between the four surrounding samples. Positions outside the map are
    /// clamped to its edge.
    pub fn height(&self, x: f32, z: f32) -> f32 {
        let grid = self.grid();
        let (gx, gz) = grid.to_grid(x, z);
        grid.sample(&self.heights, gx, gz)
    }

    /// The slope of the ground at a world position as `(dh/dx, dh/dz)`,
    /// measured across one grid cell.
    fn gradient(&self, x: f32, z: f32) -> (f32, f32) {
        let step = self.desc.cell_size();
        let dx = self.height(x + step, z) - self.height(x - step, z);
        let dz = self.height(x, z + step) - self.height(x, z - step);
        (dx / (2.0 * step), dz / (2.0 * step))
    }

    /// Unit vector pointing straight out of the ground at a world position.
    /// On flat ground this is `(0, 1, 0)`.
    pub fn normal(&self, x: f32, z: f32) -> Vec3 {
        let (dx, dz) = self.gradient(x, z);
        Vec3::new(-dx, 1.0, -dz).normalize()
    }

    /// Steepness of the ground at a world position, as the angle from
    /// horizontal in radians: 0 on flat ground, approaching `PI / 2` on a
    /// vertical cliff.
    pub fn slope(&self, x: f32, z: f32) -> f32 {
        let (dx, dz) = self.gradient(x, z);
        dx.hypot(dz).atan()
    }

    /// Elevation of the water surface at a world position, if the ground
    /// there is under water: the river or lake surface if there is inland
    /// water, otherwise sea level if the ground is below it, otherwise
    /// `None`.
    pub fn water_height(&self, x: f32, z: f32) -> Option<f32> {
        let grid = self.grid();
        let (gx, gz) = grid.to_grid(x, z);
        let ground = grid.sample(&self.heights, gx, gz);
        // Average the wet corners of the cell, weighted as in bilinear
        // interpolation; dry corners have no surface to contribute.
        let (x0, z0) = ((gx as usize).min(grid.n - 2), (gz as usize).min(grid.n - 2));
        let (u, v) = (gx - x0 as f32, gz - z0 as f32);
        let i = z0 * grid.n + x0;
        let corners = [
            (i, (1.0 - u) * (1.0 - v)),
            (i + 1, u * (1.0 - v)),
            (i + grid.n, (1.0 - u) * v),
            (i + grid.n + 1, u * v),
        ];
        let (mut sum, mut weight) = (0.0, 0.0);
        for (corner, share) in corners {
            let surface = self.water_surface[corner];
            if surface != f32::NEG_INFINITY {
                sum += surface * share;
                weight += share;
            }
        }
        if weight > 0.0 && sum / weight > ground {
            Some(sum / weight)
        } else if ground < SEA_LEVEL {
            Some(SEA_LEVEL)
        } else {
            None
        }
    }
}

/// Uplift passes on the coarsest grid per [`TerrainDesc::fluvial_iterations`].
const UPLIFT_PASSES_PER_ITERATION: u32 = 4;

/// Moves a height field to a finer grid and adds the detail the coarser
/// grid could not hold.
fn refine(layout: &Layout, heights: &[f32], from: Grid, to: usize) -> Vec<f32> {
    let grid = Grid::new(to, from.world);
    let mut fine = upsample(heights, from.n, to);
    layout.add_detail(&mut fine, grid, from.cell);
    fine
}

/// Stretches or squeezes the high ground so that the highest peak stands at
/// `peak` meters.
///
/// How much erosion takes off the summits depends on the seed, so without
/// this the tallest mountain could miss the requested height by hundreds of
/// meters. Ground below a fifth of `peak` is left alone, so the coast, the
/// lowlands and the lake keep their shape; above that the correction grows
/// smoothly with height and is largest at the summits.
fn fit_relief(heights: &mut [f32], peak: f32) {
    let highest = heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let base = 0.2 * peak;
    let span = highest - base;
    if span <= 0.0 {
        return;
    }
    // Limited so that the remapping can never turn a slope upside down, and
    // so that stretching does not pull summits into needles: the slope at
    // the top grows by twice the stretch.
    let stretch = ((peak - base) / span).clamp(0.6, 1.2) - 1.0;
    for height in heights.iter_mut().filter(|height| **height > base) {
        let above = *height - base;
        *height += stretch * above * above / span;
    }
}

/// Guarantees open sea along the outer edge of the map, whatever erosion
/// did, so the edge of the world is never visible as a wall of land.
fn sink_edges(heights: &mut [f32], grid: Grid) {
    let n = grid.n;
    for (i, height) in heights.iter_mut().enumerate() {
        let (x, z) = (i % n, i / n);
        let from_edge = x.min(z).min(n - 1 - x).min(n - 1 - z);
        if from_edge < 3 {
            *height = height.min(SEA_LEVEL - 1.5 + 0.25 * from_edge as f32);
        }
    }
}
