//! Lakes: building the rock bar that dams the main valley, and finding and
//! shaping every lake on the finished surface.
//!
//! Stream erosion alone never leaves lakes, because rivers cut their way out
//! of every hollow. Real mountain lakes sit behind something the river has
//! not cut through yet: a band of hard rock, a glacial moraine, a landslide.
//! [`build_dam`] imitates that. It tries many spots along the main river and
//! several dam heights, measures the lake each would make, and raises a low
//! bar of ground across the valley at the best one. The lake itself is then
//! not drawn by hand: the ordinary depression filling in [`crate::flow`]
//! finds it, so its level surface, its shoreline and its outlet are
//! consistent with the terrain by construction.

use crate::desc::{SEA_LEVEL, TerrainDesc};
use crate::flow::Flow;
use crate::grid::{Grid, smax, smoothstep};
use glam::Vec2;

/// Value in [`LakeMap::id`] for cells that are not part of any lake.
pub(crate) const NO_LAKE: u32 = u32::MAX;

/// A body of still inland water with a level surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Lake {
    /// Elevation of the water surface in meters above sea level. The same
    /// for every point of the lake.
    pub surface: f32,
    /// Surface area in square meters.
    pub area: f32,
    /// World-space `(x, z)` of the middle of the lake (the average position
    /// of its cells).
    pub center: Vec2,
    /// Depth of the deepest point in meters.
    pub max_depth: f32,
}

/// Which lake, if any, covers each grid cell.
pub(crate) struct LakeMap {
    /// Index into `lakes` for every cell, or [`NO_LAKE`].
    pub(crate) id: Vec<u32>,
    /// All lakes found.
    pub(crate) lakes: Vec<Lake>,
}

/// A low ridge of ground across a valley, with a notch in the middle where
/// the lake will spill over.
struct Plug {
    /// World position of the notch.
    center: Vec2,
    /// Unit vector pointing down the valley.
    downstream: Vec2,
    /// Height of the notch, which becomes the lake's water level.
    level: f32,
    /// Half the length of the flat top along the valley, in meters.
    crest: f32,
    /// How far to either side of the notch the bar may extend, in meters.
    reach: f32,
}

impl Plug {
    /// Steepness of the bar's faces: (downstream, upstream).
    const FACES: (f32, f32) = (0.2, 0.45);
    /// The bar is ignored once its top has fallen this far below the notch.
    const MAX_FALL: f32 = 60.0;

    /// Position of `p` relative to the bar: (meters downstream of its
    /// crest line, meters to the side of the notch).
    ///
    /// The crest line is not straight. Like the moraine left by a glacier
    /// it bows down the valley in the middle, and it wanders a little, so
    /// the lake's lower shore does not look like a man-made dam.
    fn local(&self, p: Vec2) -> (f32, f32) {
        let rel = p - self.center;
        let across = rel.dot(self.downstream.perp());
        let bow = 0.0022 * across * across;
        let wander = 9.0 * (across * 0.043).sin() + 5.0 * (across * 0.11 + 1.3).sin() - 4.8;
        (
            rel.dot(self.downstream) + bow + wander * smoothstep(0.0, 40.0, across.abs()),
            across.abs(),
        )
    }

    /// Height of the top of the bar at world position `p`, or `None`
    /// outside its footprint.
    fn top(&self, p: Vec2) -> Option<f32> {
        let (along, across) = self.local(p);
        if across > self.reach {
            return None;
        }
        // Lowest at the notch, rising to either side so water spills only there.
        let rise = 2.0 * smoothstep(0.0, self.crest * 1.5, across)
            + 4.0 * smoothstep(0.0, 90.0, across)
            + 1.5 * (across * 0.06).sin().abs();
        let past = if along >= 0.0 {
            Self::FACES.0 * (along - self.crest).max(0.0)
        } else {
            Self::FACES.1 * (-along - self.crest).max(0.0)
        };
        (past < Self::MAX_FALL).then_some(self.level + rise - past)
    }

    /// Radius of a circle around the notch that contains the whole bar.
    fn radius(&self) -> f32 {
        self.reach.hypot(self.crest + Self::MAX_FALL / Self::FACES.0)
            + 0.0022 * self.reach * self.reach
    }

    /// Number of cells the bar would raise, or `None` if the valley is too
    /// wide here for the bar to close it.
    fn cost(&self, heights: &[f32], grid: Grid) -> Option<f32> {
        let mut raised = 0.0;
        let mut open = false;
        grid.for_each_within((self.center.x, self.center.y), self.radius(), |i, _| {
            let (x, z) = grid.world_of(i);
            let p = Vec2::new(x, z);
            let Some(top) = self.top(p) else { return };
            if top > heights[i] {
                raised += 1.0;
                let (along, across) = self.local(p);
                let at_end = across > self.reach - 1.5 * grid.cell;
                if at_end && along.abs() <= self.crest + grid.cell {
                    open = true;
                }
            }
        });
        (!open).then_some(raised)
    }

    /// Raises the ground to the top of the bar.
    fn apply(&self, heights: &mut [f32], grid: Grid) {
        grid.for_each_within((self.center.x, self.center.y), self.radius(), |i, _| {
            let (x, z) = grid.world_of(i);
            if let Some(top) = self.top(Vec2::new(x, z)) {
                heights[i] = smax(heights[i], top, 2.0);
            }
        });
    }
}

/// Measures the lake a dam at a given cell and level would hold back.
struct Flooder<'a> {
    heights: &'a [f32],
    grid: Grid,
    flow: &'a Flow,
    /// Generation stamp per cell, so the buffer need not be cleared.
    visited: Vec<u32>,
    generation: u32,
}

impl Flooder<'_> {
    /// Counts the cells upstream of `root` that lie below `level`, walking
    /// the flow tree. Returns the number of cells and the greatest distance
    /// from the dam in meters, or `None` if more than `limit` cells flood.
    fn flood(&mut self, root: usize, level: f32, limit: usize) -> Option<(usize, f32)> {
        self.generation += 1;
        self.visited[root] = self.generation;
        let (root_x, root_z) = self.grid.world_of(root);
        let mut stack = vec![root];
        let (mut count, mut extent) = (0usize, 0.0f32);
        while let Some(cell) = stack.pop() {
            for (j, _) in self.grid.neighbors(cell) {
                let drains_here = self.flow.receiver[j] as usize == cell && j != cell;
                if drains_here && self.heights[j] < level && self.visited[j] != self.generation {
                    self.visited[j] = self.generation;
                    stack.push(j);
                    count += 1;
                    if count > limit {
                        return None;
                    }
                    let (x, z) = self.grid.world_of(j);
                    extent = extent.max((x - root_x).hypot(z - root_z));
                }
            }
        }
        Some((count, extent))
    }
}

/// Dams the main valley to make a lake of about `desc.lake_area`.
///
/// `path` lists the main river's cells from its mouth upstream, and `flow`
/// is the routing it was traced on. Returns whether a dam was built.
pub(crate) fn build_dam(
    heights: &mut [f32],
    grid: Grid,
    flow: &Flow,
    path: &[usize],
    desc: &TerrainDesc,
) -> bool {
    if desc.lake_area <= 0.0 || path.len() < 16 {
        return false;
    }
    let cell_area = grid.cell * grid.cell;
    let target = desc.lake_area / cell_area;
    let limit = (target * 3.0) as usize + 16;
    let stride = ((24.0 / grid.cell) as usize).max(1);
    let look = ((40.0 / grid.cell).ceil() as usize).max(2);
    let vertical = desc.max_height / 1400.0;
    let position = |cell: usize| {
        let (x, z) = grid.world_of(cell);
        Vec2::new(x, z)
    };
    let ground: &[f32] = heights;
    let mut flooder =
        Flooder { heights: ground, grid, flow, visited: vec![0; ground.len()], generation: 0 };
    let mut best: Option<(f32, Plug)> = None;
    // Skip the estuary and the steep headwaters.
    for k in (path.len() / 8..path.len() - path.len() / 5).step_by(stride) {
        let cell = path[k];
        let floor = ground[cell];
        if floor < 8.0 * vertical || floor > 0.4 * desc.max_height {
            continue;
        }
        let above = position(path[(k + look).min(path.len() - 1)]);
        let downstream = (position(path[k.saturating_sub(look)]) - above).normalize_or_zero();
        if downstream == Vec2::ZERO {
            continue;
        }
        for dam_height in [6.0, 9.0, 12.0, 16.0, 20.0, 25.0] {
            let level = floor + dam_height * vertical;
            // A taller dam only floods more, so stop once it is too much.
            let Some((cells, extent)) = flooder.flood(cell, level, limit) else { break };
            let area = cells as f32;
            if area < target * 0.3 {
                continue;
            }
            let plug = Plug {
                center: position(cell),
                downstream,
                level,
                crest: grid.cell.max(10.0),
                reach: 420.0,
            };
            let Some(raised) = plug.cost(ground, grid) else { continue };
            // Prefer the right size, a compact outline and a small dam.
            let length = extent.max(grid.cell);
            let width = area * cell_area / length;
            let score =
                -(area / target).ln().abs() + 0.6 * (width / length).min(1.0) - 1.5 * raised / area;
            if best.as_ref().is_none_or(|(top, _)| score > *top) {
                best = Some((score, plug));
            }
        }
    }
    match best {
        Some((_, plug)) => {
            plug.apply(heights, grid);
            true
        }
        None => false,
    }
}

/// Finds every lake on a routed surface and shapes its bed.
///
/// A lake is a connected group of cells whose filled water level is above
/// the ground. Puddles too small or too shallow to be worth drawing are
/// filled in with ground instead. Lake beds are deepened away from the
/// shore so the water is never paper-thin.
pub(crate) fn find_lakes(heights: &mut [f32], grid: Grid, flow: &Flow) -> LakeMap {
    let len = heights.len();
    let cell_area = grid.cell * grid.cell;
    let min_cells = ((4000.0 / cell_area) as usize).max(8);
    let wet: Vec<bool> = heights
        .iter()
        .zip(&flow.filled)
        .map(|(&height, &filled)| height > SEA_LEVEL && filled - height > 0.02)
        .collect();
    let mut id = vec![NO_LAKE; len];
    let mut seen = vec![false; len];
    let mut ring = vec![u32::MAX; len];
    let mut lakes = Vec::new();
    for start in 0..len {
        if seen[start] || !wet[start] {
            continue;
        }
        let level = flow.filled[start];
        let mut cells = vec![start];
        seen[start] = true;
        let mut head = 0;
        while head < cells.len() {
            let cell = cells[head];
            head += 1;
            for (j, _) in grid.neighbors(cell) {
                if !seen[j] && wet[j] && (flow.filled[j] - level).abs() < 1e-3 {
                    seen[j] = true;
                    cells.push(j);
                }
            }
        }
        let deepest = cells.iter().map(|&c| level - heights[c]).fold(0.0, f32::max);
        if cells.len() < min_cells || deepest < 1.0 {
            for &cell in &cells {
                heights[cell] = flow.filled[cell];
            }
            continue;
        }
        let lake = lakes.len() as u32;
        for &cell in &cells {
            id[cell] = lake;
        }

        // Count rings of cells inward from the shore, then make sure the
        // bed is at least a little deeper with every ring.
        let mut frontier: Vec<usize> = cells
            .iter()
            .copied()
            .filter(|&cell| grid.neighbors(cell).any(|(j, _)| id[j] != lake))
            .collect();
        for &cell in &frontier {
            ring[cell] = 0;
        }
        let mut head = 0;
        while head < frontier.len() {
            let cell = frontier[head];
            head += 1;
            for (j, _) in grid.neighbors(cell) {
                if id[j] == lake && ring[j] == u32::MAX {
                    ring[j] = ring[cell] + 1;
                    frontier.push(j);
                }
            }
        }
        let mut center = Vec2::ZERO;
        let mut max_depth = 0.0f32;
        for &cell in &cells {
            let from_shore = ring[cell] as f32 * grid.cell;
            let min_depth = (0.15 + 0.1 * from_shore).min(4.0);
            heights[cell] = heights[cell].min(level - min_depth);
            max_depth = max_depth.max(level - heights[cell]);
            let (x, z) = grid.world_of(cell);
            center += Vec2::new(x, z);
        }
        lakes.push(Lake {
            surface: level,
            area: cells.len() as f32 * cell_area,
            center: center / cells.len() as f32,
            max_depth,
        });
    }
    LakeMap { id, lakes }
}
