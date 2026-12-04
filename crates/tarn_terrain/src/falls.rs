//! Waterfalls, and the river network of a volcanic island.
//!
//! On the coastal landform a river that runs down a cliff is simply cut off
//! above it (see `trim_headwater` in [`crate::network`]). On a volcanic
//! island cliffs are everywhere, and the water going over them is the point,
//! so rivers are instead split at every steep step of their course:
//!
//! - The gentle stretches between the steps are ordinary rivers ("reaches"),
//!   each with a water surface that settles toward the next step down.
//! - Each step becomes a [`Waterfall`]: a center line from the lip of the
//!   reach above to the foot of the one below (or to the sea), close to the
//!   rock where it slopes and arcing out where it drops away. Long steep
//!   stretches that are not sheer become cascades the same way.
//! - Below a fall the water lands in a round plunge pool.
//!
//! The island also has several rivers, each with its own mouth, instead of
//! one main river: the largest catchments that reach the coast, kept apart
//! from each other, plus a few small hanging streams that leave the windward
//! cliffs high above the sea and fall straight into it.

use crate::desc::{SEA_LEVEL, TerrainDesc};
use crate::flow::{Flow, trace_upstream};
use crate::grid::Grid;
use crate::lake::LakeMap;
use crate::network::SOURCE_AREA;
use crate::river::{Network, Sample, Tracer, half_width};
use glam::{Vec2, Vec3};
use std::ops::Range;

/// Water falling or tumbling down a cliff, from the end of one river reach
/// to the start of the next (or into the sea).
#[derive(Clone, Debug, PartialEq)]
pub struct Waterfall {
    /// Center line of the falling water, from the lip down, about two
    /// meters apart. Heights only ever decrease. Where the rock below is
    /// sheer the line leaves it; where it slopes, the water runs a little
    /// above it.
    pub points: Vec<Vec3>,
    /// Width of the water at the lip, in meters.
    pub width: f32,
    /// Speed of the water going over the lip, in meters per second.
    pub speed: f32,
    /// Whether the water falls into the sea rather than into a pool.
    pub into_sea: bool,
}

impl Waterfall {
    /// Height of the fall from lip to foot, in meters.
    pub fn drop(&self) -> f32 {
        match (self.points.first(), self.points.last()) {
            (Some(top), Some(bottom)) => top.y - bottom.y,
            _ => 0.0,
        }
    }
}

/// Slope (rise over run) above which a stretch of river is a waterfall or
/// cascade instead of a river: about 22 degrees.
const STEEP: f32 = 0.4;
/// A steep stretch must drop at least this far, in meters, to count.
const MIN_DROP: f32 = 8.0;
/// Hanging streams added besides the rivers, at most.
const HANGING_STREAMS: usize = 4;

/// A waterfall within a path of cells: the last cell of the reach above
/// it and the first cell of the reach below.
#[derive(Clone, Copy, Debug)]
struct Step {
    lip: usize,
    foot: usize,
}

/// Distance between neighboring cells `a` and `b` in meters.
fn step_length(grid: Grid, a: usize, b: usize) -> f32 {
    let gap = a.abs_diff(b);
    if gap == 1 || gap == grid.n { grid.cell } else { grid.cell * std::f32::consts::SQRT_2 }
}

/// Finds the steep steps along `path`, whose water levels are `level`.
fn find_steps(path: &[usize], level: &[f32], grid: Grid) -> Vec<Step> {
    let edges = path.len().saturating_sub(1);
    let steep: Vec<bool> = (0..edges)
        .map(|k| (level[k] - level[k + 1]) / step_length(grid, path[k], path[k + 1]) > STEEP)
        .collect();
    let mut steps: Vec<Step> = Vec::new();
    let mut k = 0;
    while k < edges {
        if !steep[k] {
            k += 1;
            continue;
        }
        // A run of steep edges, bridging single gentle ones.
        let mut end = k;
        let mut j = k + 1;
        while j < edges {
            if steep[j] {
                end = j;
                j += 1;
            } else if j + 1 < edges && steep[j + 1] {
                j += 1;
            } else {
                break;
            }
        }
        let step = Step { lip: k, foot: end + 1 };
        if level[step.lip] - level[step.foot] >= MIN_DROP {
            steps.push(step);
        }
        k = end + 1;
    }
    // Steps separated by only a ledge are one fall.
    let gap = ((16.0 / grid.cell).ceil() as usize).max(3);
    let mut merged: Vec<Step> = Vec::new();
    for step in steps {
        match merged.last_mut() {
            Some(last) if step.lip < last.foot + gap => last.foot = step.foot,
            _ => merged.push(step),
        }
    }
    merged
}

/// Marks the samples near one end of a reach that ends or starts at a
/// waterfall, so that carving the channel leaves the cliff alone.
fn clip_end(samples: &mut [Sample], grid: Grid, at_end: bool) {
    let anchor = if at_end { samples.last() } else { samples.first() };
    let Some(anchor) = anchor else { return };
    let (point, normal) = if at_end { (anchor.pos, anchor.dir) } else { (anchor.pos, -anchor.dir) };
    for sample in samples.iter_mut() {
        let reach = 3.0 * half_width(sample) + 3.0 * grid.cell;
        if sample.pos.distance(point) < reach && sample.clip.is_none() {
            sample.clip = Some((point, normal));
        }
    }
}

/// Builds the rivers of an island.
struct Builder<'a> {
    tracer: Tracer<'a>,
    heights: &'a [f32],
    network: Network,
}

impl Builder<'_> {
    fn level(&self, cell: usize) -> f32 {
        self.tracer.flow.filled[cell].max(SEA_LEVEL)
    }

    fn position(&self, cell: usize) -> Vec2 {
        let (x, z) = self.tracer.grid.world_of(cell);
        Vec2::new(x, z)
    }

    /// Adds one river from its cells in downstream order: the last cell is
    /// the sea cell it runs into, or the cell of the river it joins at
    /// `join` (position and water level). Returns the ranges of samples of
    /// its reaches.
    fn add(&mut self, path: Vec<usize>, join: Option<(Vec2, f32)>) -> Vec<Range<usize>> {
        let grid = self.tracer.grid;
        let level: Vec<f32> = path.iter().map(|&cell| self.level(cell)).collect();
        // Unlike on the coastal landform the headwaters are kept: where they
        // come down a mountainside they become cascades.
        let steps = find_steps(&path, &level, grid);
        if path.len() < 3 {
            return Vec::new();
        }

        let last = path.len() - 1;
        let (end_point, end_level) = match join {
            Some((point, level)) => (Some(point), level),
            None => (None, SEA_LEVEL),
        };
        let mut reaches = Vec::new();
        // The reach above the next fall ends at its lip; the lowest reach
        // ends where the river does.
        let mut from = 0;
        let mut above: Option<Range<usize>> = None;
        for (index, step) in steps.iter().enumerate() {
            let upper = if step.lip - from >= 2 {
                let samples = self.tracer.river(&path[from..=step.lip], None, level[step.lip]);
                let range = self.push(samples);
                clip_end(&mut self.network.samples[range.clone()], grid, true);
                if above.is_some() {
                    clip_end(&mut self.network.samples[range.clone()], grid, false);
                }
                reaches.push(range.clone());
                Some(range)
            } else {
                None
            };
            // The reach below: up to the next fall, or to the end.
            let next = steps.get(index + 1).map_or(last, |next| next.lip);
            let below_len = next - step.foot;
            let lower_start = (below_len >= 2).then_some(step.foot);
            self.fall(&path, &level, *step, upper, lower_start, (end_point, end_level));
            above = Some(0..0);
            from = step.foot;
        }
        if last - from >= 2 {
            let samples = self.tracer.river(&path[from..], end_point, end_level);
            let range = self.push(samples);
            if above.is_some() {
                clip_end(&mut self.network.samples[range.clone()], grid, false);
            }
            reaches.push(range);
        }
        reaches
    }

    fn push(&mut self, samples: Vec<Sample>) -> Range<usize> {
        let start = self.network.samples.len();
        self.network.samples.extend(samples);
        let range = start..self.network.samples.len();
        self.network.rivers.push(range.clone());
        range
    }

    /// Adds the waterfall at `step`, between the reach `upper` (if the river
    /// starts above the fall) and the reach that will start at cell
    /// `lower_start` (if there is one below it). `end` is where the whole
    /// river ends, for a fall that goes all the way down to it.
    fn fall(
        &mut self,
        path: &[usize],
        level: &[f32],
        step: Step,
        upper: Option<Range<usize>>,
        lower_start: Option<usize>,
        (end_point, end_level): (Option<Vec2>, f32),
    ) {
        let grid = self.tracer.grid;
        // Falling water is not held to the grid like a channel is, so it
        // keeps its natural width.
        let width = self.tracer.natural_width(self.tracer.flow.area[path[step.lip]]);
        let (top, speed) = match &upper {
            Some(range) => {
                let lip = &self.network.samples[range.end - 1];
                (lip.pos.extend(lip.surface), lip.speed.max(1.0))
            }
            None => (self.position(path[step.lip]).extend(level[step.lip]), 1.0),
        };
        let top = Vec3::new(top.x, top.z, top.y);
        // Where the water lands.
        let last = path.len() - 1;
        let foot = if lower_start.is_some() { step.foot } else { last };
        let mut bottom_xz = self.position(path[foot]);
        if lower_start.is_none() {
            bottom_xz = end_point.unwrap_or(bottom_xz);
        }
        let into_sea = lower_start.is_none() && end_point.is_none();
        let bottom_level = if lower_start.is_some() {
            level[step.foot]
        } else if into_sea {
            SEA_LEVEL
        } else {
            end_level
        };

        // The rock the water comes down: the cells between lip and foot,
        // eased into a smooth line.
        let mut line: Vec<Vec2> = (step.lip..=foot).map(|k| self.position(path[k])).collect();
        line[0] = Vec2::new(top.x, top.z);
        *line.last_mut().expect("a fall spans two cells") = bottom_xz;
        for _ in 0..2 {
            let previous = line.clone();
            for k in 1..line.len().saturating_sub(1) {
                line[k] = (previous[k - 1] + 2.0 * previous[k] + previous[k + 1]) * 0.25;
            }
        }
        // Heights along it: free fall from the lip where the rock drops away
        // faster than that, a little above the rock elsewhere.
        let mut along = 0.0;
        let mut coarse = vec![top];
        for k in 1..line.len() {
            along += line[k].distance(line[k - 1]);
            let y = if k == line.len() - 1 {
                bottom_level
            } else {
                let (gx, gz) = grid.to_grid(line[k].x, line[k].y);
                let ground = grid.sample(self.heights, gx, gz);
                let fallen = top.y - 9.81 * along * along / (2.0 * speed * speed);
                let previous = coarse[k - 1].y;
                let steepness = ((previous - ground) / line[k].distance(line[k - 1])).clamp(0.0, 4.0);
                (ground + 0.4 + 0.5 * steepness).max(fallen).min(previous).max(bottom_level)
            };
            coarse.push(Vec3::new(line[k].x, y, line[k].y));
        }
        // Even spacing of about two meters along the line.
        let mut points = vec![coarse[0]];
        for pair in coarse.windows(2) {
            let pieces = (pair[0].distance(pair[1]) / 2.0).ceil().max(1.0) as usize;
            for piece in 1..=pieces {
                points.push(pair[0].lerp(pair[1], piece as f32 / pieces as f32));
            }
        }

        if lower_start.is_some() {
            // A plunge pool where the water lands, at the level of the
            // river below.
            let radius = (1.3 * width).max(9.0);
            let drop = top.y - bottom_level;
            self.network.pools.push(Sample {
                pos: bottom_xz,
                dir: Vec2::ZERO,
                surface: bottom_level,
                width: 2.0 * radius,
                depth: 2.0 + (0.03 * drop).min(3.0),
                speed: 0.0,
                lake: false,
                clip: None,
            });
        }
        self.network.falls.push(Waterfall { points, width, speed, into_sea });
    }
}

/// How far a stream falls over its last 40 meters before `mouth`, the
/// land cell where it meets the sea: large where it leaves a cliff top.
fn drop_to_sea(flow: &Flow, grid: Grid, mouth: usize) -> f32 {
    let mut cell = mouth;
    let mut travelled = 0.0;
    while travelled < 40.0 {
        let upstream = grid
            .neighbors(cell)
            .filter(|&(j, _)| flow.receiver[j] as usize == cell && j != cell)
            .max_by(|a, b| flow.area[a.0].total_cmp(&flow.area[b.0]));
        let Some((j, dist)) = upstream else { break };
        travelled += dist;
        cell = j;
    }
    flow.filled[cell].max(SEA_LEVEL) - SEA_LEVEL
}

/// Picks the rivers of a volcanic island on a routed surface and builds
/// their reaches, waterfalls and plunge pools.
pub(crate) fn island_network(
    heights: &[f32],
    grid: Grid,
    flow: &Flow,
    lakes: &LakeMap,
    desc: &TerrainDesc,
    avoid: &[bool],
) -> Network {
    let map_scale = (desc.world_size / 8192.0).powi(2);
    let linear = desc.world_size / 8192.0;
    let mut mouths: Vec<(f32, usize)> = flow
        .order
        .iter()
        .map(|&i| i as usize)
        .filter(|&i| {
            let r = flow.receiver[i] as usize;
            r != i && heights[r] <= SEA_LEVEL && !avoid[i]
        })
        .map(|i| (flow.area[i], i))
        .collect();
    mouths.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let position = |i: usize| {
        let (x, z) = grid.world_of(i);
        Vec2::new(x, z)
    };

    // The largest catchments, kept apart; then hanging streams that leave a
    // cliff top straight for the sea.
    let mut chosen: Vec<(usize, f32)> = Vec::new();
    let apart = |chosen: &[(usize, f32)], i: usize, spacing: f32| {
        chosen.iter().all(|&(other, _)| position(other).distance(position(i)) > spacing)
    };
    for &(area, i) in &mouths {
        if chosen.len() >= desc.rivers as usize || area < 300_000.0 * map_scale {
            break;
        }
        if apart(&chosen, i, 650.0 * linear) {
            chosen.push((i, SOURCE_AREA * map_scale));
        }
    }
    let rivers = chosen.len();
    for &(area, i) in &mouths {
        if chosen.len() >= rivers + HANGING_STREAMS || area < 40_000.0 * map_scale {
            break;
        }
        if drop_to_sea(flow, grid, i) >= 20.0 && apart(&chosen, i, 350.0 * linear) {
            chosen.push((i, 30_000.0 * map_scale));
        }
    }

    let source_area = SOURCE_AREA * map_scale;
    let mouth_area = chosen.first().map_or(source_area * 4.0, |&(i, _)| flow.area[i]);
    let tracer = Tracer { grid, flow, lakes, desc, source_area, mouth_area, cliffs: true };
    let empty = Network { samples: Vec::new(), rivers: Vec::new(), pools: Vec::new(), falls: Vec::new() };
    let mut builder = Builder { tracer, heights, network: empty };

    for (index, &(mouth, min_area)) in chosen.iter().enumerate() {
        let mut path = trace_upstream(flow, grid, mouth, min_area);
        if path.iter().any(|&cell| avoid[cell]) {
            continue;
        }
        path.reverse();
        path.push(flow.receiver[mouth] as usize);
        let main = path.clone();
        let reaches = builder.add(path, None);
        if index >= rivers || reaches.is_empty() {
            continue;
        }
        // Side streams: the largest branches joining this river, spread out.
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
        let mut taken: Vec<usize> = Vec::new();
        for (_, donor, k) in joins {
            if taken.len() >= desc.tributaries as usize {
                break;
            }
            if taken.iter().any(|&other| other.abs_diff(k) <= spacing) {
                continue;
            }
            // Join the river at its nearest sample, unless that is at a
            // waterfall.
            let at = position(main[k]);
            let Some(junction) = reaches
                .iter()
                .flat_map(|range| builder.network.samples[range.clone()].iter())
                .min_by(|a, b| a.pos.distance_squared(at).total_cmp(&b.pos.distance_squared(at)))
            else {
                continue;
            };
            if junction.clip.is_some() || junction.lake {
                continue;
            }
            let join = (junction.pos, junction.surface);
            let mut path = trace_upstream(flow, grid, donor, 80_000.0 * map_scale);
            if path.iter().any(|&cell| avoid[cell]) {
                continue;
            }
            path.reverse();
            if (path.len() as f32) * grid.cell < 150.0 {
                continue;
            }
            path.push(main[k]);
            if !builder.add(path, Some(join)).is_empty() {
                taken.push(k);
            }
        }
    }
    builder.network
}
