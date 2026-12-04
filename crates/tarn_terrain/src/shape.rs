//! Stage 1: the base landform.
//!
//! This stage decides *where things are* before any erosion runs. It is a
//! plain function from a world position to a height, built from a handful of
//! art-directed shapes and layers of noise:
//!
//! 1. **Coastline.** A signed distance field says how far inland a point is
//!    (negative values are out at sea). It starts as a simple outline, the
//!    whole map minus its edges and minus the south-west corner, and is then
//!    bent by noise into bays and headlands. A few small circles offshore add
//!    rocky islets.
//! 2. **Coastal profile.** Distance inland is turned into height: a gentle
//!    ramp where the coast is a beach, a sudden step where it is a cliff, and
//!    a sea floor that deepens with distance from shore.
//! 3. **Uplands.** Rolling foothills everywhere inland, plus a mountain range
//!    along a line in the north-east made of ridged noise.
//! 4. **Main valley.** A broad trough from the heart of the range to a bay on
//!    the south-west coast, with a wide flat basin half way down. Erosion
//!    will find this trough and put the main river and its lake in it.
//!
//! All horizontal positions are stored in "reference meters", the layout of
//! an 8192 m map, and scaled to the real map size when sampled.

use crate::desc::{Landform, TerrainDesc};
use crate::grid::{Grid, smin, smoothstep};
use crate::noise::{Rng, fbm, ridged, seed32, warp};
use crate::volcano::Volcano;
use glam::Vec2;
use rayon::prelude::*;

/// Side length of the map the layout constants below were designed for.
pub(crate) const REFERENCE_SIZE: f32 = 8192.0;
/// Peak height the vertical constants below were designed for.
const REFERENCE_HEIGHT: f32 = 1400.0;

/// How much higher than the requested peak height the mountains are raised
/// before erosion, which wears a good part of that away again (the result
/// is then scaled to the exact height).
const MASSIF_HEADROOM: f32 = 1.5;

/// Distance from `p` to the segment `a`-`b`, and how far along the segment
/// (0 at `a`, 1 at `b`) the nearest point is.
pub(crate) fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> (f32, f32) {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
    ((a + ab * t - p).length(), t)
}

/// How far inland a point is and what kind of coast is nearest.
pub(crate) struct Coast {
    /// Signed distance to the shoreline in reference meters, positive on land.
    pub(crate) inland: f32,
    /// 0 where the shore is a sandy beach, 1 where it is a rocky cliff.
    pub(crate) cliff: f32,
}

/// The art-directed plan of the landscape for one seed.
pub(crate) struct Layout {
    seed: u64,
    /// Real meters per reference meter.
    pub(crate) scale: f32,
    /// Height of the tallest peaks in meters.
    pub(crate) relief: f32,
    /// Depth of the open sea floor in meters.
    pub(crate) ocean_depth: f32,
    /// End points of the line the mountain range follows.
    range: [Vec2; 2],
    /// Control points of the main valley, from its head to the river mouth.
    valley: [Vec2; 5],
    /// Center and radius of each offshore islet.
    islets: [(Vec2, f32); 3],
    /// The plan of a volcanic island, which replaces the mountain range,
    /// the valley and the coastline above. `None` for the coastal landform.
    pub(crate) volcano: Option<Volcano>,
}

impl Layout {
    /// Lays out the landscape for a description.
    pub(crate) fn new(desc: &TerrainDesc) -> Self {
        let mut rng = Rng::new(desc.seed, 0x7A12);
        let mut jitter =
            |amount: f32| Vec2::new(rng.next_f32() - 0.5, rng.next_f32() - 0.5) * (2.0 * amount);
        let range =
            [Vec2::new(200.0, -3200.0) + jitter(200.0), Vec2::new(3200.0, -200.0) + jitter(200.0)];
        let valley = [
            Vec2::new(1500.0, -1500.0) + jitter(120.0),
            Vec2::new(1050.0, -950.0) + jitter(120.0),
            Vec2::new(500.0, -350.0) + jitter(120.0),
            Vec2::new(-100.0, 400.0) + jitter(120.0),
            Vec2::new(-800.0, 1300.0) + jitter(80.0),
        ];
        // Islets sit a few hundred meters off the south-west coast, which
        // runs along the line `x - z = -2100`.
        let seaward = Vec2::new(-1.0, 1.0).normalize();
        let islets = [0.18f32, 0.52, 0.86].map(|t| {
            let on_coast = Vec2::new(-3300.0, -1200.0).lerp(Vec2::new(1500.0, 3600.0), t);
            let offshore = 420.0 + 260.0 * (jitter(0.5).x + 0.5);
            let radius = 60.0 + 70.0 * (jitter(0.5).x + 0.5);
            (on_coast + seaward * offshore + jitter(150.0), radius)
        });
        let (volcano, islets) = match desc.landform {
            Landform::Coastal => (None, islets),
            Landform::Volcanic => {
                let volcano = Volcano::new(&mut jitter);
                let stacks = volcano.stacks(&mut jitter);
                (Some(volcano), stacks)
            }
        };
        Self {
            seed: desc.seed,
            scale: desc.world_size / REFERENCE_SIZE,
            relief: desc.max_height,
            ocean_depth: desc.ocean_depth,
            range,
            valley,
            islets,
            volcano,
        }
    }

    /// A noise seed for one named purpose, so layers never share a pattern.
    pub(crate) fn channel(&self, channel: u32) -> u32 {
        seed32(self.seed, channel)
    }

    /// Signed distance to the shoreline at reference position `q`.
    fn coast(&self, q: Vec2) -> Coast {
        if let Some(volcano) = &self.volcano {
            return volcano.coast(self, q);
        }
        let half = REFERENCE_SIZE * 0.5;
        let w = warp(q, self.channel(11), 2600.0, 380.0);
        // The land mass: everything north-east of a diagonal line, inside a
        // margin of open water along the map edges.
        let south_west = (w.x - w.y + 2100.0) * std::f32::consts::FRAC_1_SQRT_2;
        let north = w.y + half - 680.0;
        let east = half - 680.0 - w.x;
        let west = w.x + half - 520.0;
        let south = half - 520.0 - w.y;
        let mut inland = smin(south_west, smin(north, east, 900.0), 700.0);
        inland = smin(inland, smin(west, south, 500.0), 500.0);
        // Bays and headlands at three scales.
        let broad = fbm(q / 2300.0, self.channel(13), 3);
        let medium = fbm(q / 800.0, self.channel(14), 3);
        inland += broad * 900.0 + medium * 330.0 + fbm(q / 260.0, self.channel(16), 2) * 70.0;
        // A bay where the main valley reaches the sea.
        let mouth = (q - self.valley[4]).length();
        let bay = (-(mouth / 430.0).powi(2)).exp();
        inland -= 330.0 * bay;
        // Headlands (where the coast bulges out) and the mountain coasts of
        // the north and east are rocky; bays are sandy.
        let headland = smoothstep(-0.08, 0.14, medium + 0.4 * broad);
        let mountain_coast = smoothstep(1700.0, 3000.0, south_west);
        let cliff = headland.max(mountain_coast) * (1.0 - bay);
        // The map edges are always open sea.
        let edge = (half - q.x.abs()).min(half - q.y.abs());
        inland = smin(inland, edge - 170.0 - 60.0 * medium, 100.0);
        Coast { inland, cliff }
    }

    /// How much a reference position belongs to a rocky shore (0..1): the
    /// islets, and the strip of land and sea bed along cliff coasts.
    fn rocky_shore(&self, q: Vec2) -> f32 {
        if self.islets.iter().any(|(center, radius)| (q - center).length() < radius * 1.7) {
            return 1.0;
        }
        let coast = self.coast(q);
        coast.cliff * smoothstep(220.0, 60.0, coast.inland.abs())
    }

    /// Height of an islet's rock at reference position `q`: a cliff-ringed
    /// stack above water and a steep cone below, or far below the sea
    /// floor away from every islet.
    pub(crate) fn islet_height(&self, q: Vec2) -> f32 {
        let mut height = f32::NEG_INFINITY;
        for (center, radius) in self.islets {
            let lumpy = 1.0 + 0.35 * fbm((q - center) / 90.0, self.channel(15), 2);
            let inside = (radius * lumpy - (q - center).length()) * self.scale;
            let top = 0.3 * radius * smoothstep(-6.0, 22.0, inside) + 0.08 * inside.max(0.0);
            height = height.max(top - 3.0 + 0.3 * inside.min(0.0));
        }
        height
    }

    /// Height of the base landform, before any erosion, at a world position.
    pub(crate) fn height(&self, x: f32, z: f32) -> f32 {
        let q = Vec2::new(x, z) / self.scale;
        if let Some(volcano) = &self.volcano {
            return volcano.height(self, q);
        }
        let coast = self.coast(q);
        let vertical = self.relief / REFERENCE_HEIGHT;
        // Real meters inland.
        let d = coast.inland * self.scale;

        // Coastal profile: beach ramp or cliff step, both zero at the shore.
        let beach = 0.045 * d.clamp(-80.0, 80.0) + 0.02 * (d - 80.0).max(0.0);
        let step = |v: f32| smoothstep(-10.0, 28.0, v);
        let cliff_height = 14.0 + 30.0 * (0.5 + 0.5 * fbm(q / 800.0, self.channel(31), 2));
        let cliff = cliff_height * (step(d) - step(0.0)) + 0.02 * d.max(0.0);
        let coastal = beach + (cliff - beach) * coast.cliff;

        if d <= 0.0 {
            let out = -d;
            let deep = (self.ocean_depth - 4.0) * smoothstep(20.0, 1400.0 * self.scale, out)
                + coast.cliff * 6.0 * smoothstep(0.0, 50.0, out);
            let ripple = 4.0 * fbm(q / 500.0, self.channel(32), 3) * smoothstep(100.0, 600.0, out);
            return (coastal - deep + ripple).max(self.islet_height(q));
        }

        // Uplands: hills everywhere inland, mountains along the range.
        let inland = coast.inland;
        let foot = smoothstep(30.0, 600.0, inland);
        let hills = 0.5 + 0.5 * fbm(q / 700.0, self.channel(20), 5);
        let knolls = ridged(q / 520.0, self.channel(24), 4);
        let wq = warp(q, self.channel(23), 1800.0, 420.0);
        let (axis, _) = segment_distance(wq, self.range[0], self.range[1]);
        let massif = (-(axis / 1300.0).powi(2)).exp()
            * smoothstep(60.0, 1000.0, inland + 260.0 * fbm(q / 520.0, self.channel(26), 3))
            * (0.85 + 0.25 * fbm(q / 1300.0, self.channel(21), 2));
        let ridge = ridged(wq / 1500.0, self.channel(22), 6);
        // Foothills: a broad swell around the range, so the land climbs
        // toward the mountains instead of meeting them at a wall.
        let swell = (-(axis / 2900.0).powi(2)).exp()
            * foot
            * (0.6 + 0.4 * fbm(q / 1100.0, self.channel(27), 3));
        let mut upland = vertical * foot * (20.0 + 130.0 * hills * hills + 60.0 * knolls * hills)
            + 0.24 * self.relief * swell * (0.55 + 0.45 * hills)
            + MASSIF_HEADROOM * self.relief * massif.powf(1.2) * (0.45 + 1.0 * ridge);

        // The main valley: a meandering trough along the planned river
        // course, widening into a broad flat-floored basin for the lake.
        let meander = warp(q, self.channel(25), 750.0, 260.0);
        let (valley, along) = self.valley_distance(meander);
        let trough = (-(valley / 380.0).powi(2)).exp() * smoothstep(0.0, 0.2, along);
        upland *= 1.0 - 0.6 * trough;
        let basin = (-((q - self.valley[2]).length() / 620.0).powi(6)).exp();
        let floor = 0.02 * self.relief;
        if upland > floor {
            upland = floor + (upland - floor) * (1.0 - 0.94 * basin);
        }
        (coastal + upland).max(self.islet_height(q))
    }

    /// Distance to the planned valley line, and progress along it from the
    /// head (0) to the mouth (1).
    fn valley_distance(&self, q: Vec2) -> (f32, f32) {
        let segments = (self.valley.len() - 1) as f32;
        self.valley
            .windows(2)
            .enumerate()
            .map(|(i, pair)| {
                let (dist, t) = segment_distance(q, pair[0], pair[1]);
                (dist, (i as f32 + t) / segments)
            })
            .fold((f32::INFINITY, 0.0), |best, next| if next.0 < best.0 { next } else { best })
    }

    /// Samples the base landform on a grid.
    pub(crate) fn base_heights(&self, grid: Grid) -> Vec<f32> {
        let mut heights = vec![0.0f32; grid.len()];
        heights.par_chunks_mut(grid.n).enumerate().for_each(|(iz, row)| {
            for (ix, height) in row.iter_mut().enumerate() {
                let (x, z) = grid.world_pos(ix, iz);
                *height = self.height(x, z);
            }
        });
        heights
    }

    /// Adds the small-scale roughness a finer grid can show but the coarser
    /// grid it was upsampled from (with cells `coarse_cell` meters wide)
    /// could not. Steep ground gets craggy; flat ground and the sea floor
    /// stay smooth.
    pub(crate) fn add_detail(&self, heights: &mut [f32], grid: Grid, coarse_cell: f32) {
        let n = grid.n;
        let source = heights.to_vec();
        let wavelength = coarse_cell * 3.0;
        let octaves = ((coarse_cell / grid.cell).log2().ceil() as u32 + 1).clamp(1, 4);
        let seed = self.channel(50 + n as u32);
        heights.par_chunks_mut(n).enumerate().for_each(|(iz, row)| {
            for (ix, height) in row.iter_mut().enumerate() {
                let (x0, x1) = (ix.saturating_sub(1), (ix + 1).min(n - 1));
                let (z0, z1) = (iz.saturating_sub(1), (iz + 1).min(n - 1));
                let dx =
                    (source[iz * n + x1] - source[iz * n + x0]) / ((x1 - x0) as f32 * grid.cell);
                let dz =
                    (source[z1 * n + ix] - source[z0 * n + ix]) / ((z1 - z0) as f32 * grid.cell);
                let rock = smoothstep(0.2, 0.8, dx.hypot(dz));
                let land = smoothstep(1.0, 12.0, *height);
                let (x, z) = grid.world_pos(ix, iz);
                let p = Vec2::new(x, z) / wavelength;
                let crags = 2.0 * ridged(p * 0.5, seed ^ 0x77, octaves + 1) - 0.7;
                let noise = fbm(p, seed, octaves) + rock * crags;
                *height += noise * coarse_cell * (0.03 + 0.3 * rock) * land;
            }
        });
    }

    /// Cuts the features of the landform that erosion would wear away (the
    /// volcanic island's cliffs, valleys and crater) into the eroded
    /// heights. Does nothing for the coastal landform.
    pub(crate) fn reshape(&self, heights: &mut [f32], grid: Grid) {
        if let Some(volcano) = &self.volcano {
            volcano.reshape(self, heights, grid);
        }
    }

    /// Roughens steep ground with rock outcrops and ledges: a few meters
    /// across everywhere, and tens of meters across on the high peaks, so
    /// that ridgelines are jagged instead of smooth curves. This runs after
    /// erosion, which would otherwise wear the detail away again.
    pub(crate) fn add_outcrops(&self, heights: &mut [f32], grid: Grid) {
        let n = grid.n;
        let source = heights.to_vec();
        let seed = self.channel(60);
        heights.par_chunks_mut(n).enumerate().for_each(|(iz, row)| {
            for (ix, height) in row.iter_mut().enumerate() {
                let (x0, x1) = (ix.saturating_sub(1), (ix + 1).min(n - 1));
                let (z0, z1) = (iz.saturating_sub(1), (iz + 1).min(n - 1));
                let dx = (source[iz * n + x1] - source[iz * n + x0]) / (x1 - x0) as f32;
                let dz = (source[z1 * n + ix] - source[z0 * n + ix]) / (z1 - z0) as f32;
                let rock = smoothstep(0.5, 0.95, dx.hypot(dz) / grid.cell);
                if rock > 0.0 {
                    let (x, z) = grid.world_pos(ix, iz);
                    let p = Vec2::new(x, z);
                    let alpine = smoothstep(0.25, 0.7, *height / self.relief);
                    let crags = 22.0 * alpine * (ridged(p / 120.0, seed ^ 0x55, 3) - 0.35);
                    let ledges = 3.4 * (ridged(p / 46.0, seed, 3) - 0.35);
                    *height += rock * (crags + ledges + 0.9 * fbm(p / 13.0, seed ^ 0x33, 2));
                }
            }
        });
    }

    /// The steepest stable slope (as rise over run) at every grid sample.
    ///
    /// Loose material rests at about `base_angle`; hard rock, which is
    /// placed by noise and is more common high up, stands much steeper.
    /// Thermal erosion uses this so that some slopes become scree and
    /// others stay cliffs, buttresses and crags.
    pub(crate) fn talus_map(&self, grid: Grid, heights: &[f32], base_angle: f32) -> Vec<f32> {
        let seed = self.channel(40);
        let hard_angle = base_angle.max(50.0_f32.to_radians());
        let mut talus = vec![0.0f32; grid.len()];
        talus.par_chunks_mut(grid.n).enumerate().for_each(|(iz, row)| {
            for (ix, value) in row.iter_mut().enumerate() {
                let (x, z) = grid.world_pos(ix, iz);
                let q = Vec2::new(x, z) / self.scale;
                let height = heights[iz * grid.n + ix];
                let altitude = height / self.relief;
                let alpine = smoothstep(0.2, 0.7, altitude);
                // Hard rock comes in patches and, high up, in layers
                // (strata) that are warped out of the horizontal.
                let patch = fbm(q / 170.0, seed, 4);
                let warped = height + 70.0 * fbm(q / 450.0, seed ^ 0x29, 2);
                let strata = (warped * std::f32::consts::TAU / 95.0).sin();
                let hardness = 0.55 * patch + 0.22 * strata * alpine + 0.1 * alpine - 0.04;
                let hard = smoothstep(0.0, 0.35, hardness).max(self.rocky_shore(q));
                // Soil-covered lowland hills are gentler than mountain scree.
                let soft = base_angle
                    * (0.68 + 0.37 * smoothstep(0.04, 0.4, altitude))
                    * (1.0 + 0.12 * fbm(q / 900.0, seed ^ 0x51, 2));
                *value = (soft + (hard_angle - soft) * hard).tan();
            }
        });
        talus
    }
}
