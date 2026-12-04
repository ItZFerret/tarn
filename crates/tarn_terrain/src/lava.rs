//! The active volcano: a lava lake in the young cone's summit crater, and
//! the flow that spills from it down to the sea.
//!
//! The crater is cut by [`crate::volcano`] as a pit with a notch in its rim.
//! Depression filling (see [`crate::flow`]) fills the pit to the notch like
//! any other hollow, and [`crate::lake`] finds it as a lake. Here that lake
//! is turned into lava: it is taken out of the inland water, and its level,
//! a few meters lower, becomes the lava's surface. The lava then leaves
//! through the notch and follows the routed flow downhill, the way a river
//! would, until it reaches the sea. Its course is cut into the ground as a
//! shallow channel between low levees, which is how lava flows look.

use crate::desc::SEA_LEVEL;
use crate::flow::Flow;
use crate::grid::{Grid, smoothstep};
use crate::lake::{LakeMap, NO_LAKE};
use glam::{Vec2, Vec3};

/// A lava lake in a volcano's crater.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vent {
    /// Center of the lava surface. The crater walls rise all around it.
    pub position: Vec3,
    /// Radius of the lava surface in meters (as a circle of the same area).
    pub radius: f32,
}

/// A river of lava running down to the sea.
#[derive(Clone, Debug, PartialEq)]
pub struct LavaFlow {
    /// Center line of the lava surface, from the crater down to the sea,
    /// about one grid cell apart. Heights never increase.
    pub points: Vec<Vec3>,
    /// Width of the flow in meters.
    pub width: f32,
}

/// How far below the crater's spill point the lava lies, in meters.
const LAKE_DROP: f32 = 5.0;
/// Width of the lava channel in meters.
const FLOW_WIDTH: f32 = 12.0;

/// Turns the lake in the crater around world position `crater` into lava:
/// takes it out of `lakes` and returns its vent and its cells, in
/// increasing order. `None` if the crater holds no lake.
pub(crate) fn take_crater(
    lakes: &mut LakeMap,
    crater: Vec2,
    crater_radius: f32,
) -> Option<(Vent, Vec<usize>)> {
    let near = lakes.lakes.iter().enumerate().find(|(_, lake)| {
        lake.center.distance(crater) < crater_radius && lake.surface > SEA_LEVEL + 50.0
    });
    let (id, lake) = near.map(|(id, lake)| (id as u32, lake.clone()))?;
    // Take the lake out of the water, renumbering the others.
    let mut cells = Vec::new();
    for (i, lake_id) in lakes.id.iter_mut().enumerate() {
        if *lake_id == id {
            *lake_id = NO_LAKE;
            cells.push(i);
        } else if *lake_id != NO_LAKE && *lake_id > id {
            *lake_id -= 1;
        }
    }
    lakes.lakes.remove(id as usize);
    let vent = Vent {
        position: Vec3::new(lake.center.x, lake.surface - LAKE_DROP, lake.center.y),
        radius: (lake.area / std::f32::consts::PI).sqrt(),
    };
    Some((vent, cells))
}

/// Finds the course of the lava that spills from the crater whose lake
/// covered `cells` (in increasing order).
pub(crate) fn trace_flow(
    heights: &[f32],
    grid: Grid,
    flow: &Flow,
    cells: &[usize],
    vent: &Vent,
) -> Option<LavaFlow> {
    // Out through the spill point and downhill to the sea.
    let inside = |i: usize| cells.binary_search(&i).is_ok();
    let outlet = cells.iter().map(|&i| flow.receiver[i] as usize).find(|&r| !inside(r))?;
    let mut path = vec![outlet];
    let mut cell = outlet;
    while heights[cell] > SEA_LEVEL && path.len() < grid.len() {
        let next = flow.receiver[cell] as usize;
        if next == cell {
            break;
        }
        path.push(next);
        cell = next;
    }
    if path.len() < 8 {
        return None;
    }
    let mut line: Vec<Vec2> = path
        .iter()
        .map(|&i| {
            let (x, z) = grid.world_of(i);
            Vec2::new(x, z)
        })
        .collect();
    for _ in 0..4 {
        let previous = line.clone();
        for k in 1..line.len() - 1 {
            line[k] = (previous[k - 1] + 2.0 * previous[k] + previous[k + 1]) * 0.25;
        }
    }
    // The surface follows the ground a little above it, never rising.
    let mut points = Vec::with_capacity(line.len());
    let mut lowest = vent.position.y;
    for &p in &line {
        let (gx, gz) = grid.to_grid(p.x, p.y);
        let ground = grid.sample(heights, gx, gz).max(SEA_LEVEL);
        lowest = lowest.min(ground + 0.3);
        points.push(Vec3::new(p.x, lowest, p.y));
    }
    Some(LavaFlow { points, width: FLOW_WIDTH })
}

/// Marks every cell within `margin` meters of a lava flow.
pub(crate) fn near_lava(grid: Grid, flows: &[LavaFlow], margin: f32) -> Vec<bool> {
    let mut near = vec![false; grid.len()];
    for lava in flows {
        for point in &lava.points {
            grid.for_each_within((point.x, point.z), 0.5 * lava.width + margin, |i, _| near[i] = true);
        }
    }
    near
}

/// Cuts a lava flow's course into `heights` as a shallow channel between
/// levees.
pub(crate) fn cut_channel(heights: &mut [f32], grid: Grid, lava: &LavaFlow) {
    let points = &lava.points;
    let half = 0.5 * lava.width;
    let levee = 6.0;
    let mut nearest = vec![f32::INFINITY; heights.len()];
    let mut owner = vec![0u32; heights.len()];
    for (k, point) in points.iter().enumerate() {
        grid.for_each_within((point.x, point.z), half + levee, |i, dist| {
            if dist < nearest[i] {
                nearest[i] = dist;
                owner[i] = k as u32;
            }
        });
    }
    for i in 0..heights.len() {
        let dist = nearest[i];
        if dist == f32::INFINITY || heights[i] <= SEA_LEVEL {
            continue;
        }
        let surface = points[owner[i] as usize].y;
        if dist < half {
            let t = dist / half;
            heights[i] = heights[i].min(surface - 0.4 - 1.0 * (1.0 - t * t));
        } else {
            let t = (dist - half) / levee;
            let crest = surface + 0.9 * (1.0 - smoothstep(0.0, 1.0, t));
            heights[i] = heights[i].max(crest * (1.0 - t) + heights[i] * t);
        }
    }
}
