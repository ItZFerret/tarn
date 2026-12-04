//! Carving river channels into the ground and filling in the per-cell water
//! layers.
//!
//! [`crate::river`] describes each river as a line of samples with a water
//! surface, width and depth. Here that description is stamped into the
//! grid:
//!
//! - Inside the channel the ground is lowered to a rounded bed below the
//!   water surface, deepest in mid-stream.
//! - Beside it the ground is eased toward a low flood plain, so the river
//!   has banks instead of sitting in a trench or on a ledge.
//! - Every channel and lake cell gets its water surface elevation and its
//!   surface velocity.

use crate::desc::SEA_LEVEL;
use crate::grid::{Grid, smoothstep};
use crate::lake::{LakeMap, NO_LAKE};
use crate::river::{Network, Sample, half_width};

/// River water this close above sea level is left to the ocean, so the two
/// surfaces never overlap in the estuary.
const ESTUARY: f32 = 0.05;

/// Width of the strip of bank on each side that is eased toward the river.
fn bank_width(sample: &Sample, grid: Grid) -> f32 {
    (1.5 * sample.width).max(2.5 * grid.cell)
}

/// Cuts the river channels into `heights` and returns the inland water
/// surface and its velocity for every cell (lakes included).
pub(crate) fn carve(
    heights: &mut [f32],
    grid: Grid,
    network: &Network,
    lakes: &LakeMap,
) -> (Vec<f32>, Vec<[f32; 2]>) {
    let len = heights.len();
    // For every cell near a river, find the closest sample.
    let mut nearest = vec![f32::INFINITY; len];
    let mut owner = vec![0u32; len];
    for (k, sample) in network.samples.iter().enumerate() {
        if sample.lake {
            continue;
        }
        let reach = half_width(sample) + bank_width(sample, grid);
        grid.for_each_within((sample.pos.x, sample.pos.y), reach, |i, dist| {
            if dist < nearest[i] {
                nearest[i] = dist;
                owner[i] = k as u32;
            }
        });
    }

    let mut water_surface = vec![f32::NEG_INFINITY; len];
    let mut water_flow = vec![[0.0f32; 2]; len];
    for (surface, &id) in water_surface.iter_mut().zip(&lakes.id) {
        if id != NO_LAKE {
            *surface = lakes.lakes[id as usize].surface;
        }
    }
    for i in 0..len {
        let dist = nearest[i];
        if dist == f32::INFINITY || lakes.id[i] != NO_LAKE {
            continue;
        }
        let sample = &network.samples[owner[i] as usize];
        let half = half_width(sample);
        if dist < half {
            // Inside the channel: a rounded bed, deepest in the middle.
            let t = dist / half;
            let bed = sample.surface - 0.1 - (sample.depth - 0.1).max(0.0) * (1.0 - t * t);
            heights[i] = heights[i].min(bed);
            if sample.surface > SEA_LEVEL + ESTUARY {
                let speed = sample.speed * (1.0 - 0.7 * t * t);
                water_surface[i] = sample.surface;
                water_flow[i] = [sample.dir.x * speed, sample.dir.y * speed];
            }
        } else {
            // On the bank: pull the ground toward a gently rising flood
            // plain, strongly next to the water and not at all at the edge.
            let t = (dist - half) / bank_width(sample, grid);
            let plain = sample.surface + 0.3 + 1.2 * t * t;
            let pull = 1.0 - smoothstep(0.0, 1.0, t);
            let weight = if heights[i] > plain { 0.85 * pull } else { pull * pull };
            heights[i] += (plain - heights[i]) * weight;
        }
    }
    smooth_flow(grid, &water_surface, &mut water_flow);

    // Make sure no dry cell next to water is lower than that water.
    for i in 0..len {
        let level = water_surface[i];
        if level == f32::NEG_INFINITY {
            continue;
        }
        for (j, _) in grid.neighbors(i) {
            if water_surface[j] == f32::NEG_INFINITY && heights[j] > SEA_LEVEL {
                heights[j] = heights[j].max(level + 0.03);
            }
        }
    }
    (water_surface, water_flow)
}

/// Averages the velocity of each water cell with its wet neighbors, so the
/// current eases in and out of lakes and across the channel.
fn smooth_flow(grid: Grid, water_surface: &[f32], water_flow: &mut [[f32; 2]]) {
    let wet: Vec<usize> =
        (0..water_surface.len()).filter(|&i| water_surface[i] != f32::NEG_INFINITY).collect();
    for _ in 0..2 {
        let smoothed: Vec<[f32; 2]> = wet
            .iter()
            .map(|&i| {
                let mut sum = [water_flow[i][0] * 2.0, water_flow[i][1] * 2.0];
                let mut weight = 2.0;
                for (j, _) in grid.neighbors(i) {
                    if water_surface[j] != f32::NEG_INFINITY {
                        sum = [sum[0] + water_flow[j][0], sum[1] + water_flow[j][1]];
                        weight += 1.0;
                    }
                }
                [sum[0] / weight, sum[1] / weight]
            })
            .collect();
        for (&i, flow) in wet.iter().zip(smoothed) {
            water_flow[i] = flow;
        }
    }
}
