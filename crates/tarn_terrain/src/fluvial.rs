//! Stage 2: fluvial erosion, the stage that makes noise look like mountains.
//!
//! Rivers cut down into rock faster where they carry more water and where
//! they run steeper. Geologists write this as the *stream-power law*:
//!
//! ```text
//! erosion rate = K * (catchment area)^m * slope
//! ```
//!
//! Applying it over and over makes water gather into channels, channels cut
//! valleys, and the valleys branch upstream like a tree ("dendritic"
//! drainage), leaving sharp ridges between them. Plain noise never has this
//! structure, which is why it does not look like real terrain.
//!
//! Each pass routes water over the current surface (see [`crate::flow`]),
//! then lowers every cell toward the cell it drains to. Cells are visited
//! from the sea upstream, and each one is solved with an implicit step (it
//! uses the *already updated* height of its receiver), which stays stable
//! however strong the erosion is. Two refinements keep the result natural:
//!
//! - A river never cuts below a gentle *graded profile*: big rivers settle
//!   at a low slope, small streams at a steeper one. Without this the main
//!   river would saw a canyon down to sea level far inland.
//! - Hollows that the flood had to fill are silted up instead of eroded, so
//!   no pits survive.
//!
//! After every pass, big rivers also widen their valley floors sideways,
//! and a little thermal erosion lets valley walls slump back to a stable
//! angle, turning slots into proper valleys.

use crate::desc::SEA_LEVEL;
use crate::erosion::thermal;
use crate::flow::{dispersed_area, route};
use crate::grid::Grid;
use rayon::prelude::*;

/// Exponent on catchment area in the stream-power law.
const AREA_EXPONENT: f32 = 0.5;
/// Slope a river with a catchment of [`GRADED_AREA`] settles at.
const GRADED_SLOPE: f32 = 0.012;
/// Catchment area in square meters at which the graded slope applies.
const GRADED_AREA: f32 = 1.0e7;
/// How quickly the graded slope steepens as the catchment shrinks.
const CONCAVITY: f32 = 0.45;
/// Erodibility times time step: the share of its drop a channel loses per
/// pass, per meter of square-root catchment and per meter of run.
const STRENGTH: f32 = 0.06;
/// Talus slope (rise over run) of rock with normal erodibility.
const SOFT_TALUS: f32 = 0.73;
/// Share of a hollow's depth that fills with silt per pass.
const SILTING: f32 = 0.5;

/// The gentlest slope a river draining `area` square meters will cut to.
fn graded_slope(area: f32) -> f32 {
    (GRADED_SLOPE * (GRADED_AREA / area).powf(CONCAVITY)).min(1.0)
}

/// Runs `iterations` passes of stream-power erosion over `heights`.
///
/// If `uplift` is given, it is added to the heights before every pass. This
/// is how the mountains are made: instead of starting from finished peaks
/// and sawing into them, the land rises a little each pass (as real ranges
/// do) while rivers cut into it. Drainage gets organized while the relief
/// is still low, so hollows are drained by gorges as they form instead of
/// filling up into unnatural flat plains.
pub(crate) fn erode(
    heights: &mut Vec<f32>,
    uplift: Option<&[f32]>,
    grid: Grid,
    talus: &[f32],
    iterations: u32,
) {
    let diagonal = grid.cell * std::f32::consts::SQRT_2;
    for _ in 0..iterations {
        if let Some(uplift) = uplift {
            heights.iter_mut().zip(uplift).for_each(|(height, rise)| *height += rise);
        }
        let flow = route(heights, grid);
        let areas = dispersed_area(&flow, heights, grid);
        for &cell in &flow.order {
            let i = cell as usize;
            let r = flow.receiver[i] as usize;
            if r == i {
                continue;
            }
            let here = heights[i];
            let below = heights[r].max(SEA_LEVEL);
            if here <= below {
                // Inside a hollow: silt it up toward its water level.
                heights[i] = here + (flow.filled[i] - here) * SILTING;
                continue;
            }
            let gap = i.abs_diff(r);
            let dist = if gap == 1 || gap == grid.n { grid.cell } else { diagonal };
            let area = areas[i];
            // Hard rock (which also stands steeper) erodes more slowly.
            let resistance = (talus[i] / SOFT_TALUS).max(1.0).powi(2);
            let factor = STRENGTH * area.powf(AREA_EXPONENT) / (dist * resistance);
            let graded = below + graded_slope(area) * dist;
            heights[i] = ((here + factor * below) / (1.0 + factor)).max(graded).min(here);
        }
        widen_valleys(heights, grid, &flow.order, &areas);
        thermal(heights, grid, talus, 2, None);
        creep(heights, grid, talus);
    }
}

/// Soil creep: on soil-covered ground, frost, roots and burrowing animals
/// slowly move soil from convex ground (hilltops) into concave ground
/// (hollows). Mathematically this is diffusion of height. It rounds the
/// crests of lowland hills and leaves bedrock mountains sharp, which is the
/// main visible difference between the two.
fn creep(heights: &mut [f32], grid: Grid, talus: &[f32]) {
    /// Diffusion per pass on fully soft ground, as a share of the
    /// difference to the neighbors' average. At most 0.25 to stay stable.
    const RATE: f32 = 0.08;
    let n = grid.n;
    let current = heights.to_vec();
    heights.par_chunks_mut(n).enumerate().for_each(|(iz, row)| {
        if iz == 0 || iz == n - 1 {
            return;
        }
        for (ix, height) in row.iter_mut().enumerate().take(n - 1).skip(1) {
            let i = iz * n + ix;
            if current[i] <= SEA_LEVEL {
                continue;
            }
            let soft = crate::grid::smoothstep(0.95, 0.62, talus[i]);
            let around = 0.25 * (current[i - 1] + current[i + 1] + current[i - n] + current[i + n]);
            *height += (around - current[i]) * RATE * soft;
        }
    });
}

/// Lateral erosion: big rivers swing from side to side over time and plane
/// off a flat valley floor much wider than their channel. Every cell that
/// carries a large flow pulls the ground around it down toward its own
/// level, over a distance that grows with the size of the river.
fn widen_valleys(heights: &mut [f32], grid: Grid, order: &[u32], areas: &[f32]) {
    /// Half-width of the valley floor in meters per square-root meter of
    /// catchment, and its upper limit in meters.
    const REACH: (f32, f32) = (0.05, 150.0);
    /// Share of the height above the valley floor removed per pass.
    const RATE: f32 = 0.3;
    for &cell in order {
        let i = cell as usize;
        let reach = (REACH.0 * areas[i].sqrt()).min(REACH.1);
        if reach < grid.cell {
            continue;
        }
        let level = heights[i];
        grid.for_each_within(grid.world_of(i), reach, |j, dist| {
            // The floor rises gently away from the river so it still drains.
            let floor = level + 0.3 + 0.03 * dist;
            if heights[j] > floor {
                heights[j] -= (heights[j] - floor) * RATE * (1.0 - dist / reach);
            }
        });
    }
}
