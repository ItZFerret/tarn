//! Choosing the river network: which valleys carry a river, where each
//! river starts and where it ends.
//!
//! Flow accumulation (see [`crate::flow`]) gives every cell the area of land
//! draining through it. A river is simply a chain of cells where that area
//! is large:
//!
//! - The **main river** ends at the coastal cell with the largest catchment
//!   and is followed upstream, always into the longest branch, to the point
//!   where the catchment becomes too small to feed a river.
//! - Its **tributaries** are the largest side branches that drain into it,
//!   kept apart from each other so they do not bunch up.
//!
//! The cell chains are handed to [`crate::river`] to be turned into smooth
//! center lines with a water surface.

use crate::desc::{Landform, SEA_LEVEL, TerrainDesc};
use crate::flow::{Flow, trace_upstream};
use crate::grid::{Grid, smoothstep};
use crate::lake::LakeMap;
use crate::river::{Network, Tracer};
use glam::Vec2;

/// The land cell where the main river meets the sea: the coastal cell with
/// the largest catchment, favoring the open south-west coast.
pub(crate) fn main_mouth(heights: &[f32], grid: Grid, flow: &Flow) -> Option<usize> {
    flow.order
        .iter()
        .map(|&i| i as usize)
        .filter(|&i| {
            let r = flow.receiver[i] as usize;
            r != i && heights[r] <= SEA_LEVEL
        })
        .map(|i| {
            let (x, z) = grid.world_of(i);
            let open = 0.4 + 0.6 * smoothstep(0.2, -0.2, (x - z) / grid.world);
            (flow.area[i] * open, i)
        })
        .fold(None, |best: Option<(f32, usize)>, next| match best {
            Some(top) if top.0 >= next.0 => Some(top),
            _ => Some(next),
        })
        .map(|(_, i)| i)
}

/// Smallest catchment, in square meters on the reference map, that counts
/// as the start of the main river.
pub(crate) const SOURCE_AREA: f32 = 120_000.0;

/// Cuts off the top of a river (given as cells in downstream order) where
/// it would run straight down a mountain face. A stream that steep is a
/// string of waterfalls, not a river with a bed and banks, so the river
/// starts below the last reach steeper than about 22 degrees.
fn trim_headwater(path: &mut Vec<usize>, flow: &Flow, grid: Grid) {
    const STEEPEST: f32 = 0.4;
    let look = ((80.0 / grid.cell).ceil() as usize).max(2);
    let level = |k: usize| flow.filled[path[k]].max(SEA_LEVEL);
    let start = (0..path.len().saturating_sub(look))
        .rev()
        .find(|&k| level(k) - level(k + look) > STEEPEST * look as f32 * grid.cell)
        .map_or(0, |k| k + look);
    path.drain(..start);
}

/// Picks the main river and its tributaries on a routed surface and builds
/// their samples. On a volcanic island no river passes a cell marked in
/// `avoid` (the coastal landform has nothing to avoid).
pub(crate) fn trace_network(
    heights: &[f32],
    grid: Grid,
    flow: &Flow,
    lakes: &LakeMap,
    desc: &TerrainDesc,
    avoid: &[bool],
) -> Network {
    if desc.landform == Landform::Volcanic {
        return crate::falls::island_network(heights, grid, flow, lakes, desc, avoid);
    }
    let mut network =
        Network { samples: Vec::new(), rivers: Vec::new(), pools: Vec::new(), falls: Vec::new() };
    let Some(mouth) = main_mouth(heights, grid, flow) else { return network };
    let map_scale = (desc.world_size / 8192.0).powi(2);
    // Main river: upstream from the mouth, then flipped to run downstream,
    // with the sea cell it drains into added so the line reaches the water.
    let mut main = trace_upstream(flow, grid, mouth, SOURCE_AREA * map_scale);
    main.reverse();
    trim_headwater(&mut main, flow, grid);
    let (source_area, mouth_area) = (flow.area[main[0]], flow.area[mouth]);
    let tracer = Tracer { grid, flow, lakes, desc, source_area, mouth_area, cliffs: false };
    main.push(flow.receiver[mouth] as usize);
    network.samples = tracer.river(&main, None, SEA_LEVEL);
    network.rivers.push(0..network.samples.len());

    // Tributaries: the largest side branches, spread out along the river.
    let mut joins: Vec<(f32, usize, usize)> = Vec::new();
    for (k, &cell) in main.iter().enumerate() {
        for (j, _) in grid.neighbors(cell) {
            let on_main = k > 0 && main[k - 1] == j;
            let drains_here = flow.receiver[j] as usize == cell && j != cell;
            if drains_here && !on_main && flow.area[j] >= 150_000.0 * map_scale {
                joins.push((flow.area[j], j, k));
            }
        }
    }
    joins.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let spacing = (200.0 / grid.cell) as usize;
    let mut chosen: Vec<(usize, usize)> = Vec::new();
    for (_, donor, k) in joins {
        if chosen.len() >= desc.tributaries as usize {
            break;
        }
        if chosen.iter().all(|&(_, other)| other.abs_diff(k) > spacing) {
            chosen.push((donor, k));
        }
    }
    for (donor, k) in chosen {
        let mut path = trace_upstream(flow, grid, donor, 80_000.0 * map_scale);
        path.reverse();
        trim_headwater(&mut path, flow, grid);
        if (path.len() as f32) * grid.cell < 150.0 {
            continue;
        }
        path.push(main[k]);
        // Join the main river at its nearest point, at that point's level.
        let (x, z) = grid.world_of(main[k]);
        let cell = Vec2::new(x, z);
        let Some(junction) = network.samples[network.rivers[0].clone()]
            .iter()
            .min_by(|a, b| a.pos.distance_squared(cell).total_cmp(&b.pos.distance_squared(cell)))
        else {
            continue;
        };
        let (end, end_level) = (junction.pos, junction.surface);
        let start = network.samples.len();
        network.samples.extend(tracer.river(&path, Some(end), end_level));
        network.rivers.push(start..network.samples.len());
    }
    network
}
