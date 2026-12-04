//! Flow routing: where rain that lands on each cell ends up.
//!
//! Three classic steps, done together in [`route`]:
//!
//! 1. **Depression filling** (the "priority-flood" algorithm of Barnes et
//!    al.). Imagine the sea rising slowly and flooding the land from the
//!    coast inward, always advancing into the lowest cell on the water's
//!    edge. When the flood has to climb over a rim to reach a hollow, the
//!    hollow fills up to the height of that rim. The result is a "filled"
//!    surface with no pits, on which water can always run downhill to the
//!    sea. Where the filled surface is above the ground there is a lake.
//! 2. **Flow direction** ("D8"). Every cell sends its water to one of its
//!    eight neighbors: the one reached by the steepest descent on the filled
//!    surface. Inside flat lakes the flood order is used instead, which
//!    always leads to the lake's outlet.
//! 3. **Flow accumulation.** Visiting cells from the highest to the lowest
//!    and passing each cell's total on to its receiver gives, for every
//!    cell, the area of land that drains through it. Big numbers are rivers.

use crate::desc::SEA_LEVEL;
use crate::grid::Grid;
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// The result of routing water over a height field.
pub(crate) struct Flow {
    /// The ground raised to the water level of any hollow it lies in.
    pub(crate) filled: Vec<f32>,
    /// Index of the cell each cell drains to. Sea cells and land cells on
    /// the map edge drain to themselves.
    pub(crate) receiver: Vec<u32>,
    /// All land cells, ordered so that every cell comes after its receiver.
    pub(crate) order: Vec<u32>,
    /// Upstream catchment area of each land cell in square meters,
    /// including the cell itself.
    pub(crate) area: Vec<f32>,
}

/// Maps a float to an integer that sorts the same way.
fn sort_key(value: f32) -> u32 {
    let bits = value.to_bits();
    if bits & 0x8000_0000 != 0 { !bits } else { bits | 0x8000_0000 }
}

/// Raises any land that lies below sea level but is cut off from the open
/// sea to just above sea level. The renderer draws the ocean wherever the
/// ground is below sea level, so such hollows would otherwise show up as
/// stray pools of sea water in the middle of the land.
pub(crate) fn seal_inland_basins(heights: &mut [f32], grid: Grid) {
    let mut open = vec![false; heights.len()];
    let mut stack: Vec<usize> =
        (0..heights.len()).filter(|&i| grid.is_border(i) && heights[i] <= SEA_LEVEL).collect();
    for &i in &stack {
        open[i] = true;
    }
    while let Some(i) = stack.pop() {
        for (j, _) in grid.neighbors(i) {
            if !open[j] && heights[j] <= SEA_LEVEL {
                open[j] = true;
                stack.push(j);
            }
        }
    }
    for (height, open) in heights.iter_mut().zip(open) {
        if *height <= SEA_LEVEL && !open {
            *height = SEA_LEVEL + 0.2;
        }
    }
}

/// Fills depressions, picks a flow direction for every land cell and
/// accumulates catchment areas. See the module documentation.
pub(crate) fn route(heights: &[f32], grid: Grid) -> Flow {
    let len = heights.len();
    let is_sea = |i: usize| heights[i] <= SEA_LEVEL;
    let mut filled = heights.to_vec();
    let mut parent: Vec<u32> = (0..len as u32).collect();
    let mut closed = vec![false; len];
    // Entries are (water level, insertion number, cell). The insertion
    // number makes cells at equal level leave in the order they entered, so
    // the flood spreads evenly across flat areas and is fully repeatable.
    let mut heap = BinaryHeap::new();
    let mut sequence = 0u32;
    for i in 0..len {
        if is_sea(i) {
            closed[i] = true;
            if grid.neighbors(i).any(|(j, _)| !is_sea(j)) {
                heap.push(Reverse((sort_key(SEA_LEVEL), sequence, i as u32)));
                sequence += 1;
            }
        } else if grid.is_border(i) {
            closed[i] = true;
            heap.push(Reverse((sort_key(heights[i]), sequence, i as u32)));
            sequence += 1;
        }
    }
    let mut order = Vec::with_capacity(len);
    while let Some(Reverse((_, _, cell))) = heap.pop() {
        let c = cell as usize;
        let level = if is_sea(c) {
            SEA_LEVEL
        } else {
            order.push(cell);
            filled[c]
        };
        for (j, _) in grid.neighbors(c) {
            if closed[j] {
                continue;
            }
            closed[j] = true;
            filled[j] = heights[j].max(level);
            parent[j] = cell;
            heap.push(Reverse((sort_key(filled[j]), sequence, j as u32)));
            sequence += 1;
        }
    }

    let receiver: Vec<u32> = (0..len)
        .into_par_iter()
        .map(|i| {
            if is_sea(i) || parent[i] as usize == i {
                return i as u32;
            }
            let level = |j: usize| if is_sea(j) { SEA_LEVEL } else { filled[j] };
            let mut best = parent[i];
            let mut steepest = 0.0;
            for (j, dist) in grid.neighbors(i) {
                let slope = (filled[i] - level(j)) / dist;
                if slope > steepest {
                    steepest = slope;
                    best = j as u32;
                }
            }
            best
        })
        .collect();

    let mut area = vec![0.0f32; len];
    let cell_area = grid.cell * grid.cell;
    for &i in order.iter().rev() {
        let i = i as usize;
        area[i] += cell_area;
        let r = receiver[i] as usize;
        if r != i && !is_sea(r) {
            area[r] += area[i];
        }
    }
    Flow { filled, receiver, order, area }
}

/// Catchment areas with each cell's water shared among *all* its lower
/// neighbors, in proportion to how steeply each one lies below it.
///
/// Sending all water to a single neighbor (as [`route`] does) is right for
/// tracing rivers, but on an even hillside it draws parallel streaks along
/// the grid directions. Sharing the water spreads it over smooth slopes and
/// still concentrates it wherever the ground funnels it together, so
/// erosion driven by these areas cuts valleys only where valleys belong.
pub(crate) fn dispersed_area(flow: &Flow, heights: &[f32], grid: Grid) -> Vec<f32> {
    let is_sea = |i: usize| heights[i] <= SEA_LEVEL;
    let cell_area = grid.cell * grid.cell;
    let mut area = vec![0.0f32; heights.len()];
    for &cell in flow.order.iter().rev() {
        let i = cell as usize;
        area[i] += cell_area;
        let total = area[i];
        let here = flow.filled[i];
        let mut shares = [(0usize, 0.0f32); 8];
        let (mut count, mut sum) = (0, 0.0);
        for (j, dist) in grid.neighbors(i) {
            let level = if is_sea(j) { SEA_LEVEL } else { flow.filled[j] };
            if level < here {
                let slope = (here - level) / dist;
                let weight = slope * slope.sqrt();
                shares[count] = (j, weight);
                count += 1;
                sum += weight;
            }
        }
        if count == 0 {
            // On the flat surface of a filled hollow: follow the flood.
            let r = flow.receiver[i] as usize;
            if r != i && !is_sea(r) {
                area[r] += total;
            }
        }
        for &(j, weight) in &shares[..count] {
            if !is_sea(j) {
                area[j] += total * weight / sum;
            }
        }
    }
    area
}

/// Follows the flow tree upstream from `start` along the longest channel,
/// where a channel is any cell draining at least `min_area` square meters.
/// Returns the cells visited, starting with `start`.
///
/// Choosing the longest branch at every fork, instead of the one with the
/// most water, makes a river's main stem the one that comes from furthest
/// away: from the mountains, not from a nearby marsh.
pub(crate) fn trace_upstream(flow: &Flow, grid: Grid, start: usize, min_area: f32) -> Vec<usize> {
    // Length of the longest channel above every cell, found by handing
    // lengths down the flow tree from the highest cells to the lowest.
    let mut length = vec![0.0f32; flow.receiver.len()];
    for &cell in flow.order.iter().rev() {
        let i = cell as usize;
        let r = flow.receiver[i] as usize;
        if r != i && flow.area[i] >= min_area {
            let gap = i.abs_diff(r);
            let step = if gap == 1 || gap == grid.n { 1.0 } else { std::f32::consts::SQRT_2 };
            length[r] = length[r].max(length[i] + step);
        }
    }
    let mut path = vec![start];
    let mut cell = start;
    loop {
        let next = grid
            .neighbors(cell)
            .map(|(j, _)| j)
            .filter(|&j| flow.receiver[j] as usize == cell && j != cell && flow.area[j] >= min_area)
            .fold(None, |best: Option<usize>, j| match best {
                Some(b) if length[b] >= length[j] => Some(b),
                _ => Some(j),
            });
        match next {
            Some(j) => {
                path.push(j);
                cell = j;
            }
            None => return path,
        }
    }
}
