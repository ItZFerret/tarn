//! Rivers: giving each river a smooth center line and a water surface that
//! only ever falls on its way down.
//!
//! Flow accumulation (see [`crate::flow`]) already says where water
//! gathers, but only as a staircase of grid cells. Rivers are made from it
//! in four steps, the middle two of which live in this module:
//!
//! 1. **Pick the rivers** ([`crate::network`]): the main river and its
//!    largest side branches, each as a chain of cells.
//! 2. **Smooth the course.** The cell-to-cell path is relaxed into a
//!    flowing line, swung into meanders on gentle ground and resampled at
//!    even steps.
//! 3. **Set the water surface.** At each step the surface starts from the
//!    lowest ground under the channel, is forced to never rise downstream,
//!    is lowered slightly so the water sits below its banks, and is smoothed
//!    without ever being raised. Across a lake it is the lake's level.
//! 4. **Carve** ([`crate::channel`]): a rounded channel is cut below the
//!    surface, wider and deeper where the river carries more water, and the
//!    ground beside it is eased into a small flood plain.

use crate::desc::{SEA_LEVEL, TerrainDesc};
use crate::flow::Flow;
use crate::grid::{Grid, smoothstep};
use crate::lake::{LakeMap, NO_LAKE};
use glam::{Vec2, Vec3};
use std::ops::Range;

/// One point on the center line of a [`River`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiverPoint {
    /// World position of the water surface at the center of the channel:
    /// `y` is the surface elevation in meters above sea level.
    pub position: Vec3,
    /// Width of the channel in meters. Grows with the land the river
    /// drains, from `river_source_width` to `river_mouth_width`, but is
    /// never less than three grid cells so that the carved channel is
    /// continuous in the height grid.
    pub width: f32,
    /// Depth of the water at the center of the channel in meters.
    pub depth: f32,
    /// Speed of the water at the center of the channel in meters per second.
    pub speed: f32,
}

/// The center line of one river, from its source to where it ends.
///
/// The main river ends in the sea. A tributary ends where it joins another
/// river or a lake. Points are spaced about one grid cell apart, and the
/// surface elevation never increases from one point to the next.
#[derive(Clone, Debug, PartialEq)]
pub struct River {
    /// The points of the center line in downstream order.
    pub points: Vec<RiverPoint>,
}

/// One step along a river's center line, at half-cell spacing.
pub(crate) struct Sample {
    /// World-space `(x, z)`.
    pub(crate) pos: Vec2,
    /// Unit vector pointing downstream.
    pub(crate) dir: Vec2,
    /// Elevation of the water surface.
    pub(crate) surface: f32,
    /// Channel width in meters.
    pub(crate) width: f32,
    /// Water depth at the center in meters.
    pub(crate) depth: f32,
    /// Speed at the center in meters per second.
    pub(crate) speed: f32,
    /// Whether this step crosses a lake.
    pub(crate) lake: bool,
    /// A line this sample's channel stops at, where its river goes over a
    /// waterfall: `(point, normal)`. Ground on the `normal` side of the
    /// line through `point` is left alone, so the cliff keeps its edge.
    pub(crate) clip: Option<(Vec2, Vec2)>,
}

impl Sample {
    /// Whether the channel of this sample may shape the ground at `p`.
    pub(crate) fn reaches(&self, p: Vec2) -> bool {
        self.clip.is_none_or(|(point, normal)| (p - point).dot(normal) <= 0.0)
    }
}

/// All rivers as one list of samples; `rivers[0]` is the main river.
pub(crate) struct Network {
    /// Samples of every river, each river in downstream order.
    pub(crate) samples: Vec<Sample>,
    /// The range of `samples` belonging to each river.
    pub(crate) rivers: Vec<Range<usize>>,
    /// Plunge pools at the foot of waterfalls: round basins, one sample
    /// each, `width` across.
    pub(crate) pools: Vec<Sample>,
    /// The waterfalls between the rivers' reaches.
    pub(crate) falls: Vec<crate::falls::Waterfall>,
}

impl Network {
    /// The rivers in the form handed to users of the crate.
    pub(crate) fn rivers(&self) -> Vec<River> {
        let point = |s: &Sample| RiverPoint {
            position: Vec3::new(s.pos.x, s.surface, s.pos.y),
            width: s.width,
            depth: s.depth,
            speed: s.speed,
        };
        self.rivers
            .iter()
            .map(|range| {
                let samples = &self.samples[range.clone()];
                let mut points: Vec<RiverPoint> = samples.iter().step_by(2).map(point).collect();
                if samples.len().is_multiple_of(2) {
                    points.extend(samples.last().map(point));
                }
                River { points }
            })
            .collect()
    }
}

/// Half the width of the channel.
pub(crate) fn half_width(sample: &Sample) -> f32 {
    sample.width * 0.5
}

/// Shared inputs for turning cell paths into rivers.
pub(crate) struct Tracer<'a> {
    /// The sample grid.
    pub(crate) grid: Grid,
    /// Flow routing over the final, dammed terrain.
    pub(crate) flow: &'a Flow,
    /// Which cells are lake, and each lake's level.
    pub(crate) lakes: &'a LakeMap,
    /// The terrain description, for the channel widths.
    pub(crate) desc: &'a TerrainDesc,
    /// Catchment of the main river at its source, in square meters. With
    /// `mouth_area`, the yardstick for channel width and depth.
    pub(crate) source_area: f32,
    /// Catchment of the main river at its mouth, in square meters.
    pub(crate) mouth_area: f32,
    /// Whether rivers may end or start at a cliff. The ground under a
    /// sample then ignores cells far below the channel, which are the foot
    /// of a waterfall rather than the river's bed.
    pub(crate) cliffs: bool,
}

impl Tracer<'_> {
    /// Builds the samples of one river from its cells in downstream order.
    ///
    /// `end_level` is the water level the river must come down to at its
    /// last sample: sea level, or the surface of the river it joins. For a
    /// tributary, `end` is the point on that river's center line where the
    /// two meet.
    pub(crate) fn river(&self, path: &[usize], end: Option<Vec2>, end_level: f32) -> Vec<Sample> {
        let grid = self.grid;
        let step = grid.cell * 0.5;
        // Sea cells have no catchment of their own: carry the last value on.
        let mut areas: Vec<f32> = path.iter().map(|&cell| self.flow.area[cell]).collect();
        for k in 1..areas.len() {
            if areas[k] <= 0.0 {
                areas[k] = areas[k - 1];
            }
        }
        // Relax the staircase of cell centers into a smooth line.
        let mut line: Vec<Vec2> = path
            .iter()
            .map(|&cell| {
                let (x, z) = grid.world_of(cell);
                Vec2::new(x, z)
            })
            .collect();
        if let (Some(last), Some(end)) = (line.last_mut(), end) {
            *last = end;
        }
        relax(&mut line, 6);
        self.meander(&mut line, path, &areas);
        relax(&mut line, 2);

        // Resample at even steps.
        let mut samples = Vec::new();
        let mut at = 0.0;
        for (k, pair) in line.windows(2).enumerate() {
            let length = pair[0].distance(pair[1]);
            while at < length {
                let t = at / length;
                let area = areas[k] + (areas[k + 1] - areas[k]) * t;
                samples.push(self.sample(pair[0].lerp(pair[1], t), area));
                at += step;
            }
            at -= length;
        }
        if let (Some(&end), Some(&area)) = (line.last(), areas.last()) {
            samples.push(self.sample(end, area));
        }
        let count = samples.len();

        // Even out the jumps in width where tributaries join.
        for _ in 0..8 {
            let previous: Vec<(f32, f32)> = samples.iter().map(|s| (s.width, s.depth)).collect();
            for k in 1..count.saturating_sub(1) {
                let (a, b, c) = (previous[k - 1], previous[k], previous[k + 1]);
                samples[k].width = (a.0 + 2.0 * b.0 + c.0) * 0.25;
                samples[k].depth = (a.1 + 2.0 * b.1 + c.1) * 0.25;
            }
        }

        let ground: Vec<f32> = samples.iter().map(|s| self.ground_under(s)).collect();
        let surface = settle_surface(&samples, &ground, end_level, step);

        // Direction and speed from the finished surface. Speed follows
        // Manning's formula: faster where deeper and steeper.
        for k in 0..count {
            let (a, b) = (k.saturating_sub(4), (k + 4).min(count - 1));
            let run = ((b - a) as f32 * step).max(step);
            let slope = ((surface[a] - surface[b]) / run).max(0.0);
            let sample = &mut samples[k];
            sample.surface = surface[k];
            sample.speed = if sample.lake {
                0.05
            } else {
                (25.0 * sample.depth.powf(2.0 / 3.0) * slope.sqrt()).clamp(0.3, 3.0)
            };
        }
        let positions: Vec<Vec2> = samples.iter().map(|s| s.pos).collect();
        for _ in 0..6 {
            let previous: Vec<f32> = samples.iter().map(|s| s.speed).collect();
            for k in 1..count.saturating_sub(1) {
                samples[k].speed = (previous[k - 1] + 2.0 * previous[k] + previous[k + 1]) * 0.25;
            }
        }
        for (k, sample) in samples.iter_mut().enumerate() {
            let (a, b) = (k.saturating_sub(3), (k + 3).min(count - 1));
            sample.dir = (positions[b] - positions[a]).normalize_or_zero();
        }
        samples
    }

    /// Swings the center line from side to side on gentle reaches, the way
    /// rivers meander across their flood plains. Bigger rivers make bigger
    /// loops; steep reaches, lakes and both ends of the river stay put.
    fn meander(&self, line: &mut [Vec2], path: &[usize], areas: &[f32]) {
        let grid = self.grid;
        let count = line.len();
        let look = ((60.0 / grid.cell).ceil() as usize).max(2);
        let level = |k: usize| self.flow.filled[path[k]].max(SEA_LEVEL);
        // Distance along the river to the nearest lake, in meters.
        let on_lake = |k: usize| self.lakes.id[path[k]] != NO_LAKE;
        let mut to_lake = vec![f32::INFINITY; count];
        for k in 0..count {
            let before = if k > 0 { to_lake[k - 1] + grid.cell } else { f32::INFINITY };
            to_lake[k] = if on_lake(k) { 0.0 } else { before };
        }
        for k in (0..count.saturating_sub(1)).rev() {
            to_lake[k] = to_lake[k].min(to_lake[k + 1] + grid.cell);
        }
        let original = line.to_vec();
        let total: f32 = original.windows(2).map(|pair| pair[0].distance(pair[1])).sum();
        let (mut travelled, mut phase) = (0.0f32, 0.0f32);
        for k in 1..count.saturating_sub(1) {
            let segment = original[k].distance(original[k - 1]);
            let width = self.width(areas[k]);
            travelled += segment;
            phase += std::f32::consts::TAU * segment / (11.0 * width);
            let (a, b) = (k.saturating_sub(look), (k + look).min(count - 1));
            let run = original[b] - original[a];
            let slope = (level(a) - level(b)).max(0.0) / run.length().max(grid.cell);
            let gentle = smoothstep(0.06, 0.015, slope);
            let ends =
                smoothstep(0.0, 150.0, travelled) * smoothstep(0.0, 150.0, total - travelled);
            let clear = smoothstep(40.0, 200.0, to_lake[k]);
            let swing = (1.5 * width).min(0.02 * areas[k].sqrt()) * gentle * ends * clear;
            line[k] = original[k] + run.normalize_or_zero().perp() * swing * phase.sin();
        }
    }

    /// Size of a river draining `area` square meters, from 0 at the source
    /// of the main river to 1 at its mouth. Rivers grow with the square
    /// root of the land they drain.
    fn size(&self, area: f32) -> f32 {
        let (small, large) = (self.source_area.sqrt(), self.mouth_area.sqrt());
        ((area.sqrt() - small) / (large - small).max(1.0)).clamp(0.0, 1.0)
    }

    /// Channel width in meters for a river draining `area` square meters.
    ///
    /// Never less than three grid cells. A narrower channel cannot be
    /// stored reliably in the height grid: where it runs diagonally, the
    /// ground interpolated between its cells and its banks would rise
    /// above the water and cut the river into separate pools.
    pub(crate) fn width(&self, area: f32) -> f32 {
        self.natural_width(area).max(3.0 * self.grid.cell)
    }

    /// Width in meters a river draining `area` square meters would have if
    /// it did not have to fit the grid: from `river_source_width` to
    /// `river_mouth_width`.
    pub(crate) fn natural_width(&self, area: f32) -> f32 {
        let (narrow, wide) = (self.desc.river_source_width, self.desc.river_mouth_width);
        narrow + (wide - narrow) * self.size(area)
    }

    /// A sample at `pos` for a river draining `area` square meters there.
    fn sample(&self, pos: Vec2, area: f32) -> Sample {
        let share = self.size(area);
        Sample {
            pos,
            dir: Vec2::ZERO,
            surface: 0.0,
            width: self.width(area),
            depth: 1.0 + 3.0 * share,
            speed: 0.0,
            lake: self.lakes.id[self.grid.nearest(pos.x, pos.y)] != NO_LAKE,
            clip: None,
        }
    }

    /// The lowest pit-filled ground under the channel at a sample, or the
    /// lake level if the sample is on a lake.
    fn ground_under(&self, sample: &Sample) -> f32 {
        let id = self.lakes.id[self.grid.nearest(sample.pos.x, sample.pos.y)];
        if id != NO_LAKE {
            return self.lakes.lakes[id as usize].surface;
        }
        let mut lowest = f32::INFINITY;
        let reach = half_width(sample);
        let floor = if self.cliffs {
            let center = self.flow.filled[self.grid.nearest(sample.pos.x, sample.pos.y)];
            center - (0.5 * reach).max(3.0)
        } else {
            f32::NEG_INFINITY
        };
        self.grid.for_each_within((sample.pos.x, sample.pos.y), reach, |i, _| {
            let level = self.flow.filled[i].max(SEA_LEVEL);
            if level >= floor {
                lowest = lowest.min(level);
            }
        });
        lowest
    }
}

/// Smooths a line by repeatedly moving every point toward the middle of
/// its two neighbors. The end points stay where they are.
fn relax(line: &mut [Vec2], passes: u32) {
    for _ in 0..passes {
        let previous = line.to_vec();
        for k in 1..line.len().saturating_sub(1) {
            line[k] = (previous[k - 1] + 2.0 * previous[k] + previous[k + 1]) * 0.25;
        }
    }
}

/// Turns the ground heights under a river into a water surface that never
/// rises downstream, sits a little below the banks, is level on lakes and
/// ends at `end_level`.
fn settle_surface(samples: &[Sample], ground: &[f32], end_level: f32, step: f32) -> Vec<f32> {
    /// How far below its banks a river runs, in meters.
    const FREEBOARD: f32 = 0.4;
    let count = samples.len();
    let mut surface = Vec::with_capacity(count);
    let (mut lowest, mut since_lake) = (f32::INFINITY, f32::INFINITY);
    for (sample, &height) in samples.iter().zip(ground) {
        // Follow the ground down, never back up. A lake resets the level,
        // and the drop below the banks grows back gradually after it.
        lowest = if sample.lake { height } else { lowest.min(height) };
        since_lake = if sample.lake { 0.0 } else { since_lake + step };
        surface.push(lowest - FREEBOARD * smoothstep(0.0, 30.0, since_lake));
    }
    // Walking upstream, never let the surface be lower than it is further
    // down: that would ask water to run uphill.
    let monotone = |surface: &mut [f32]| {
        let mut below = end_level;
        for value in surface.iter_mut().rev() {
            *value = value.max(below);
            below = *value;
        }
    };
    monotone(&mut surface);
    if let (Some(last), Some(sample)) = (surface.last_mut(), samples.last())
        && !sample.lake
    {
        *last = end_level;
    }
    // Smooth by only ever lowering: taking the smaller of the surface and
    // its local average rounds off steps without lifting water above ground.
    for _ in 0..12 {
        let previous = surface.clone();
        for k in 1..count.saturating_sub(1) {
            if samples[k].lake {
                continue;
            }
            let window = &previous[k.saturating_sub(4)..(k + 5).min(count)];
            let mean = window.iter().sum::<f32>() / window.len() as f32;
            surface[k] = surface[k].min(mean);
        }
        monotone(&mut surface);
    }
    surface
}
