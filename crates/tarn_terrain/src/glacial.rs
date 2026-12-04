//! Stage 2b: glacial erosion, which turns river-cut mountains into alpine
//! ones.
//!
//! Rivers cut V-shaped valleys that branch evenly down every face. High
//! mountains look different because ice age glaciers reworked them:
//! snow collected in hollows above the snow line, compacted into ice and
//! flowed downhill, grinding the valleys it filled into wide U-shaped
//! troughs with steep walls and flat floors. Where several glaciers started
//! next to each other they scooped out bowls (*cirques*) and left knife-edge
//! ridges (*arêtes*) and horn-shaped peaks between them.
//!
//! The model here is deliberately simple and runs on the coarse grid:
//!
//! 1. **Ice flux.** Water is routed over the surface as for rivers, but
//!    only ground above the equilibrium line altitude (ELA, roughly the
//!    snow line of a colder climate) contributes, and every cell below it
//!    melts some of what arrives. The result is how much ice passes through
//!    each cell, as an equivalent catchment area.
//! 2. **Erosion along the flow.** Ice lowers its bed in proportion to how
//!    much ice there is and how steep the bed is, but never below a gentle
//!    slope toward the cell it flows to, so glaciers flatten valley floors
//!    into long steps instead of drilling pits.
//! 3. **Widening.** Every glacier cell pulls the ground beside it down
//!    toward a parabola centred on itself, as wide as the glacier: this is
//!    what turns a V into a U.
//!
//! A few rounds of this are enough; the result is then refined by the
//! finer stages like any other relief.

use crate::flow::route;
use crate::grid::{Grid, smoothstep};

/// Glacier half-width in meters per square-root meter of ice catchment.
const WIDTH_PER_ROOT_AREA: f32 = 0.11;
/// Widest glacier half-width in meters.
const MAX_HALF_WIDTH: f32 = 520.0;
/// How quickly valley walls rise away from the glacier's centre line: the
/// height of the parabola at the glacier's edge, as a share of its width.
const WALL_RISE: f32 = 0.85;
/// Share of the height above the parabola removed per round.
const WIDEN_RATE: f32 = 0.35;
/// Bed lowering per round, per meter of fourth-root ice catchment and per
/// unit of slope.
const ABRASION: f32 = 0.9;
/// Slope a glacier floor settles at.
const FLOOR_SLOPE: f32 = 0.06;
/// Melting below the ELA: square meters of ice catchment lost per square
/// meter of glacier surface per 100 m below the ELA.
const MELT: f32 = 5.0;
/// Smallest ice catchment, in square meters, that makes a glacier.
const MIN_ICE: f32 = 2.0e5;

/// Carves glacial valleys into `heights` for `rounds` rounds. `ela` is the
/// altitude in meters above which snow accumulates into ice; `strength`
/// scales how much the ice erodes (0 turns the stage off).
pub(crate) fn carve(heights: &mut [f32], grid: Grid, ela: f32, strength: f32, rounds: u32) {
    if strength <= 0.0 {
        return;
    }
    let cell_area = grid.cell * grid.cell;
    let diagonal = grid.cell * std::f32::consts::SQRT_2;
    for _ in 0..rounds {
        let flow = route(heights, grid);
        // Ice flux: accumulate from the highest cells down, which is the
        // reverse of the routing order.
        let mut ice = vec![0.0f32; heights.len()];
        for &cell in flow.order.iter().rev() {
            let i = cell as usize;
            let height = heights[i];
            let gain = cell_area * smoothstep(ela - 60.0, ela + 220.0, height);
            // Below the ELA ice melts over the glacier's whole width, and
            // faster the lower it gets.
            let width =
                2.0 * (WIDTH_PER_ROOT_AREA * ice[i].sqrt()).clamp(grid.cell, MAX_HALF_WIDTH);
            let melt = width * grid.cell * MELT * ((ela - height) / 100.0).max(0.0);
            ice[i] = (ice[i] + gain - melt).max(0.0);
            let r = flow.receiver[i] as usize;
            if r != i {
                ice[r] += ice[i];
            }
        }

        // Erosion along the flow, downstream first so each cell sees its
        // receiver's new height.
        for &cell in &flow.order {
            let i = cell as usize;
            let r = flow.receiver[i] as usize;
            if r == i || ice[i] < MIN_ICE {
                continue;
            }
            let gap = i.abs_diff(r);
            let dist = if gap == 1 || gap == grid.n { grid.cell } else { diagonal };
            let drop = heights[i] - heights[r];
            if drop <= 0.0 {
                continue;
            }
            let slope = drop / dist;
            let lowered = heights[i] - strength * ABRASION * ice[i].powf(0.25) * slope;
            heights[i] = lowered.max(heights[r] + FLOOR_SLOPE * dist).min(heights[i]);
        }

        // Widening into a U, smallest glaciers first so the big trunk
        // valleys have the last word where they meet.
        let mut glaciers: Vec<usize> = (0..heights.len()).filter(|&i| ice[i] >= MIN_ICE).collect();
        glaciers.sort_by(|&a, &b| ice[a].total_cmp(&ice[b]));
        for i in glaciers {
            let half_width = (WIDTH_PER_ROOT_AREA * ice[i].sqrt()).min(MAX_HALF_WIDTH);
            if half_width < grid.cell * 1.5 {
                continue;
            }
            let level = heights[i];
            let rise = WALL_RISE * half_width;
            let rate = WIDEN_RATE * strength.min(1.0);
            grid.for_each_within(grid.world_of(i), half_width, |j, dist| {
                let t = dist / half_width;
                let wall = level + rise * t * t;
                if heights[j] > wall {
                    heights[j] -= (heights[j] - wall) * rate;
                }
            });
        }
    }
}
