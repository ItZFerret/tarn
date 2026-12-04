//! Stage 8: surface masks for material blending, derived from the finished
//! terrain and water.
//!
//! - **Shore distance** says how far each point is from the nearest
//!   shoreline of any water (sea, lake or river).
//! - **Wetness** marks ground that would be damp: beside rivers and lakes,
//!   on the wet part of beaches, and in gullies that collect runoff.
//! - **Sediment** marks ground made of loose deposited material rather than
//!   bedrock: gravel on valley floors and flood plains, scree under cliffs,
//!   silt on lake and river beds, sand on beaches.

use crate::desc::SEA_LEVEL;
use crate::grid::{Grid, blur, smoothstep};
use rayon::prelude::*;

/// The finished mask layers.
pub(crate) struct Masks {
    /// See [`crate::Terrain::wetness`].
    pub(crate) wetness: Vec<f32>,
    /// See [`crate::Terrain::sediment`].
    pub(crate) sediment: Vec<f32>,
    /// See [`crate::Terrain::shore_distance`].
    pub(crate) shore_distance: Vec<f32>,
}

/// What the masks are computed from.
pub(crate) struct MaskInputs<'a> {
    /// Final ground heights.
    pub(crate) heights: &'a [f32],
    /// Inland water surface per cell, negative infinity where dry.
    pub(crate) water_surface: &'a [f32],
    /// Catchment area per cell in square meters.
    pub(crate) flow_accumulation: &'a [f32],
    /// Net depth of material laid down by droplet erosion, in meters.
    pub(crate) deposit: &'a [f32],
    /// Depth of rubble laid down by thermal erosion, in meters.
    pub(crate) scree: &'a [f32],
}

/// Chamfer distance transform. On entry `dist` is 0 on source cells and
/// infinity elsewhere; on exit it holds the approximate distance in meters
/// to the nearest source cell, and `carry` holds that source cell's value.
fn spread(grid: Grid, dist: &mut [f32], carry: &mut [f32]) {
    const DIAGONAL: f32 = std::f32::consts::SQRT_2;
    const FORWARD: [(isize, isize, f32); 4] =
        [(-1, 0, 1.0), (0, -1, 1.0), (-1, -1, DIAGONAL), (1, -1, DIAGONAL)];
    const BACKWARD: [(isize, isize, f32); 4] =
        [(1, 0, 1.0), (0, 1, 1.0), (1, 1, DIAGONAL), (-1, 1, DIAGONAL)];
    let n = grid.n as isize;
    let mut relax = |x: isize, z: isize, offsets: &[(isize, isize, f32); 4]| {
        let i = (z * n + x) as usize;
        for &(dx, dz, step) in offsets {
            let (jx, jz) = (x + dx, z + dz);
            if jx < 0 || jz < 0 || jx >= n || jz >= n {
                continue;
            }
            let j = (jz * n + jx) as usize;
            let candidate = dist[j] + step * grid.cell;
            if candidate < dist[i] {
                dist[i] = candidate;
                carry[i] = carry[j];
            }
        }
    };
    for z in 0..n {
        for x in 0..n {
            relax(x, z, &FORWARD);
        }
    }
    for z in (0..n).rev() {
        for x in (0..n).rev() {
            relax(x, z, &BACKWARD);
        }
    }
}

/// Steepness (rise over run) at every cell, from central differences.
fn slopes(heights: &[f32], grid: Grid) -> Vec<f32> {
    let n = grid.n;
    let mut slope = vec![0.0f32; heights.len()];
    slope.par_chunks_mut(n).enumerate().for_each(|(iz, row)| {
        for (ix, value) in row.iter_mut().enumerate() {
            let (x0, x1) = (ix.saturating_sub(1), (ix + 1).min(n - 1));
            let (z0, z1) = (iz.saturating_sub(1), (iz + 1).min(n - 1));
            let dx = (heights[iz * n + x1] - heights[iz * n + x0]) / ((x1 - x0) as f32 * grid.cell);
            let dz = (heights[z1 * n + ix] - heights[z0 * n + ix]) / ((z1 - z0) as f32 * grid.cell);
            *value = dx.hypot(dz);
        }
    });
    slope
}

/// Computes all masks. See the module documentation.
pub(crate) fn build(grid: Grid, inputs: &MaskInputs<'_>) -> Masks {
    let heights = inputs.heights;
    let len = heights.len();
    let inland = |i: usize| inputs.water_surface[i] != f32::NEG_INFINITY;
    let is_water = |i: usize| inland(i) || heights[i] <= SEA_LEVEL;

    // Distance from dry land to water, carrying the level of that water.
    let mut to_water = vec![f32::INFINITY; len];
    let mut level = vec![SEA_LEVEL; len];
    // Distance from water to dry land.
    let mut to_land = vec![f32::INFINITY; len];
    let mut unused = vec![0.0f32; len];
    for i in 0..len {
        if is_water(i) {
            to_water[i] = 0.0;
            level[i] = if inland(i) { inputs.water_surface[i] } else { SEA_LEVEL };
        } else {
            to_land[i] = 0.0;
        }
    }
    spread(grid, &mut to_water, &mut level);
    spread(grid, &mut to_land, &mut unused);
    drop(unused);
    let half = grid.cell * 0.5;
    let shore_distance: Vec<f32> = to_water
        .iter()
        .zip(&to_land)
        .map(|(&water, &land)| if water > 0.0 { water - half } else { half - land })
        .collect();

    let slope = slopes(heights, grid);
    let mut wetness = vec![0.0f32; len];
    let mut sediment = vec![0.0f32; len];
    wetness.par_iter_mut().zip(sediment.par_iter_mut()).enumerate().for_each(|(i, (wet, sed))| {
        let height = heights[i];
        let above = (height - level[i]).max(0.0);
        let runoff = inputs.flow_accumulation[i].max(1.0).log10();
        let flat = smoothstep(0.35, 0.1, slope[i]);
        let by_sea = level[i] <= SEA_LEVEL + 0.01;

        let riparian = (-to_water[i] / 14.0).exp() * (-above / 2.0).exp();
        let gully = 0.6 * smoothstep(3.7, 5.7, runoff) * smoothstep(0.9, 0.3, slope[i]);
        let swash =
            if by_sea { smoothstep(1.0, 0.0, height) * (-to_water[i] / 30.0).exp() } else { 0.0 };
        *wet = if is_water(i) { 1.0 } else { riparian.max(gully).max(swash) };

        let laid = smoothstep(0.3, 3.0, inputs.deposit[i]);
        let rubble = 0.6 * smoothstep(0.5, 4.0, inputs.scree[i]);
        let plain = flat * (-to_water[i] / 25.0).exp() * (-above / 2.5).exp();
        let valley = 0.7 * smoothstep(4.3, 6.0, runoff) * flat;
        let beach = if by_sea {
            flat * smoothstep(4.0, 1.5, height)
                * smoothstep(-8.0, -3.0, height)
                * (-(to_water[i] / 60.0).powi(2)).exp()
        } else {
            0.0
        };
        let bed = if inland(i) { 1.0 } else { 0.0 };
        *sed = laid.max(rubble).max(plain).max(valley).max(beach).max(bed);
    });

    let mut wetness = blur(&wetness, grid.n, 1.0);
    for (i, wet) in wetness.iter_mut().enumerate() {
        *wet = if is_water(i) { 1.0 } else { wet.clamp(0.0, 1.0) };
    }
    let mut sediment = blur(&sediment, grid.n, 1.2);
    sediment.iter_mut().for_each(|sed| *sed = sed.clamp(0.0, 1.0));
    Masks { wetness, sediment, shore_distance }
}
