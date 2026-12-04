//! Fine-scale erosion: thermal (rock crumbling into scree) and hydraulic
//! (raindrops cutting gullies and laying down sediment).

use crate::desc::SEA_LEVEL;
use crate::grid::{Grid, OFFSETS, blur};
use crate::noise::Rng;
use rayon::prelude::*;

/// Thermal erosion: wherever the ground is steeper than the local talus
/// slope, material slides from the higher cell to the lower one.
///
/// Frost and heat break rock off steep faces; the rubble comes to rest
/// below at its "angle of repose". Repeating this turns ragged noise into
/// clean cliffs with scree aprons beneath them. `talus` holds the steepest
/// stable slope (rise over run) for each cell.
///
/// Each pass looks only at the heights from the previous pass, so the rows
/// can be processed on many threads and the answer does not depend on how
/// the work was split. If `settled` is given, the depth of material that
/// came to rest on each cell is added to it.
pub(crate) fn thermal(
    heights: &mut Vec<f32>,
    grid: Grid,
    talus: &[f32],
    iterations: u32,
    mut settled: Option<&mut [f32]>,
) {
    /// Share of the excess height moved across one pair of cells per pass.
    /// Small enough that eight neighbors together cannot overshoot.
    const RATE: f32 = 0.06;
    let n = grid.n;
    let last = n as isize - 1;
    let mut next = vec![0.0f32; heights.len()];
    for _ in 0..iterations {
        let current: &[f32] = heights;
        next.par_chunks_mut(n).enumerate().for_each(|(iz, row)| {
            for (ix, out) in row.iter_mut().enumerate() {
                let i = iz * n + ix;
                let here = current[i];
                let mut delta = 0.0;
                for &(dx, dz, dist) in &OFFSETS {
                    let (jx, jz) = (ix as isize + dx, iz as isize + dz);
                    if jx < 0 || jz < 0 || jx > last || jz > last {
                        continue;
                    }
                    let j = jz as usize * n + jx as usize;
                    let stable = 0.5 * (talus[i] + talus[j]) * dist * grid.cell;
                    let diff = current[j] - here;
                    if diff > stable {
                        delta += (diff - stable) * RATE;
                    } else if diff < -stable {
                        delta += (diff + stable) * RATE;
                    }
                }
                *out = here + delta;
            }
        });
        if let Some(settled) = settled.as_deref_mut() {
            for ((total, new), old) in settled.iter_mut().zip(&next).zip(heights.iter()) {
                *total += (new - old).max(0.0);
            }
        }
        std::mem::swap(heights, &mut next);
    }
}

/// Tuning constants of the droplet simulation. Lengths are in cells and
/// heights in "cells of rise", so slopes are true slopes.
mod droplet {
    /// How much a drop keeps its heading instead of turning downhill (0..1).
    pub(super) const INERTIA: f32 = 0.08;
    /// Sediment a drop can carry per unit of slope, speed and water.
    pub(super) const CAPACITY: f32 = 0.9;
    /// Carrying capacity on flat ground, so drops never stall completely.
    pub(super) const MIN_CAPACITY: f32 = 0.0004;
    /// Share of the spare capacity a drop fills by eroding, per step.
    pub(super) const ERODE: f32 = 0.25;
    /// Share of the excess sediment a drop lays down, per step.
    pub(super) const DEPOSIT: f32 = 0.25;
    /// Share of its water a drop loses per step.
    pub(super) const EVAPORATE: f32 = 0.012;
    /// How strongly falling speeds a drop up.
    pub(super) const GRAVITY: f32 = 1.2;
    /// Share of its kinetic energy a drop loses per step.
    pub(super) const FRICTION: f32 = 0.12;
    /// Steps a drop lives for at most.
    pub(super) const LIFETIME: u32 = 90;
    /// Radius of the patch of ground a drop erodes, in meters.
    pub(super) const RADIUS: f32 = 5.0;
}

/// Height of the surface and its gradient at a continuous grid position.
fn surface(heights: &[f32], n: usize, x: f32, z: f32) -> (f32, f32, f32) {
    let (xi, zi) = (x as usize, z as usize);
    let (u, v) = (x - xi as f32, z - zi as f32);
    let i = zi * n + xi;
    let (h00, h10, h01, h11) = (heights[i], heights[i + 1], heights[i + n], heights[i + n + 1]);
    let gx = (h10 - h00) * (1.0 - v) + (h11 - h01) * v;
    let gz = (h01 - h00) * (1.0 - u) + (h11 - h10) * u;
    let height =
        h00 * (1.0 - u) * (1.0 - v) + h10 * u * (1.0 - v) + h01 * (1.0 - u) * v + h11 * u * v;
    (height, gx, gz)
}

/// Hydraulic erosion by simulated raindrops.
///
/// Each drop lands at a random spot on land and rolls downhill. A fast drop
/// on a steep slope can carry a lot of sediment, so it picks material up and
/// cuts a gully; when it slows down on flatter ground it can carry less and
/// drops the excess, building fans and valley floors. Hundreds of thousands
/// of drops together carve the fine drainage pattern that makes terrain look
/// weathered.
///
/// Drops are simulated one after another in a fixed order, because each one
/// changes the ground the next one sees; that keeps the result repeatable.
/// The net depth of deposited (positive) or removed (negative) material in
/// meters is added to `deposit`.
pub(crate) fn hydraulic(
    heights: &mut [f32],
    grid: Grid,
    seed: u64,
    drops: u32,
    deposit: &mut [f32],
) {
    use droplet::*;
    let n = grid.n;
    // Work in cell units so that a height difference of 1 is a 45 degree slope.
    let to_cells = 1.0 / grid.cell;
    heights.iter_mut().for_each(|h| *h *= to_cells);
    let sea = SEA_LEVEL * to_cells;

    // The erosion brush: weights that fall off linearly from the center.
    let radius = (RADIUS * to_cells).max(1.5);
    let reach = radius.ceil() as isize;
    let mut brush: Vec<(isize, f32)> = Vec::new();
    for dz in -reach..=reach {
        for dx in -reach..=reach {
            let weight = radius - (dx as f32).hypot(dz as f32);
            if weight > 0.0 {
                brush.push((dz * n as isize + dx, weight));
            }
        }
    }
    let total: f32 = brush.iter().map(|&(_, weight)| weight).sum();
    brush.iter_mut().for_each(|(_, weight)| *weight /= total);

    let margin = (reach + 2) as f32;
    let span = n as f32 - 2.0 * margin;
    let mut change = vec![0.0f32; heights.len()];
    for drop in 0..drops {
        let mut rng = Rng::new(seed ^ 0x00D2_0F1E, u64::from(drop));
        let (mut x, mut z) = (margin + rng.next_f32() * span, margin + rng.next_f32() * span);
        let (mut dir_x, mut dir_z) = (0.0f32, 0.0f32);
        let (mut speed, mut water, mut sediment) = (1.0f32, 1.0f32, 0.0f32);
        for _ in 0..LIFETIME {
            let (height, gx, gz) = surface(heights, n, x, z);
            if height <= sea {
                break;
            }
            let cell = z as usize * n + x as usize;
            let (u, v) = (x.fract(), z.fract());
            dir_x = dir_x * INERTIA - gx * (1.0 - INERTIA);
            dir_z = dir_z * INERTIA - gz * (1.0 - INERTIA);
            let length = dir_x.hypot(dir_z);
            if length < 1e-6 {
                let angle = rng.next_f32() * std::f32::consts::TAU;
                (dir_x, dir_z) = (angle.cos(), angle.sin());
            } else {
                dir_x /= length;
                dir_z /= length;
            }
            x += dir_x;
            z += dir_z;
            if x < margin || z < margin || x >= n as f32 - margin || z >= n as f32 - margin {
                break;
            }
            let (new_height, _, _) = surface(heights, n, x, z);
            let drop_height = new_height - height;
            let capacity = (-drop_height * speed * water * CAPACITY).max(MIN_CAPACITY);
            if sediment > capacity || drop_height > 0.0 {
                // Going uphill: fill the hollow behind us. Otherwise shed
                // part of what we can no longer carry.
                let amount = if drop_height > 0.0 {
                    drop_height.min(sediment)
                } else {
                    (sediment - capacity) * DEPOSIT
                };
                sediment -= amount;
                let corners = [
                    (cell, (1.0 - u) * (1.0 - v)),
                    (cell + 1, u * (1.0 - v)),
                    (cell + n, (1.0 - u) * v),
                    (cell + n + 1, u * v),
                ];
                for (i, weight) in corners {
                    heights[i] += amount * weight;
                    change[i] += amount * weight;
                }
            } else {
                // Never dig deeper than the step down, or drops would drill pits.
                let amount = ((capacity - sediment) * ERODE).min(-drop_height);
                for &(offset, weight) in &brush {
                    let i = (cell as isize + offset) as usize;
                    heights[i] -= amount * weight;
                    change[i] -= amount * weight;
                }
                sediment += amount;
            }
            speed = (speed * speed * (1.0 - FRICTION) - drop_height * GRAVITY).max(0.0).sqrt();
            water *= 1.0 - EVAPORATE;
        }
    }
    heights.iter_mut().for_each(|h| *h *= grid.cell);
    for (total, change) in deposit.iter_mut().zip(&change) {
        *total += change * grid.cell;
    }
}

/// Blends each height a little toward the average of its surroundings,
/// which removes the cell-sized roughness droplet erosion leaves behind
/// without softening ridges and valleys.
pub(crate) fn soften(heights: &mut [f32], grid: Grid, amount: f32) {
    let smooth = blur(heights, grid.n, 0.8);
    heights.par_iter_mut().zip(&smooth).for_each(|(height, smooth)| {
        if *height > SEA_LEVEL - 2.0 {
            *height += (smooth - *height) * amount;
        }
    });
}
