//! The base landform of a [`Landform::Volcanic`](crate::Landform::Volcanic)
//! island, and the reshaping that erosion alone cannot do.
//!
//! The island is two volcanoes grown together, after the older Hawaiian
//! islands. The trade winds blow from the north-east, so that side is wet and
//! worn back hard, and the south-west side lies in the lee:
//!
//! - An **old shield volcano** fills most of the island. Its summit has
//!   weathered into a broad, gently domed plateau. Erosion cuts radial valleys
//!   into its flanks.
//! - Three **amphitheater valleys** bite into its windward side: flat floors
//!   at sea level and near-vertical walls rising to the plateau, the way
//!   groundwater sapping hollows out valleys on wet volcanic islands. Streams
//!   that reach their rims fall down the walls.
//! - **Sea cliffs.** The windward coast has been cut back by the waves faster
//!   than the streams could cut down, so the smaller valleys end in the air
//!   above the sea and their streams fall straight into it.
//! - The **leeward coast** is gentle, with sandy bays and rocky lava points,
//!   and a **fringing reef** offshore: a shallow lagoon behind a crest that
//!   nearly reaches the surface, then a drop-off into deep water.
//! - A **young cone** stands on the south-east lobe of the island, still
//!   active: a pit crater at its summit holds a lava lake, which spills
//!   through a notch in the rim and down to the sea (see [`crate::lava`]).
//!
//! The valleys, cliffs and crater are shaped twice. A rough version is in
//! the base landform, so that erosion routes the drainage into them, and
//! [`Layout::reshape`] cuts them again afterwards, because erosion wears
//! steep walls back into ramps.

use crate::grid::{Grid, smax, smin, smoothstep};
use crate::noise::{fbm, ridged, warp};
use crate::shape::{Coast, Layout, REFERENCE_SIZE, segment_distance};
use glam::Vec2;
use rayon::prelude::*;
use std::f32::consts::FRAC_1_SQRT_2;

/// Where the trade winds come from: the windward side faces this way.
const NORTH_EAST: Vec2 = Vec2::new(FRAC_1_SQRT_2, -FRAC_1_SQRT_2);

/// Radius of the young cone's summit crater, in real meters.
pub(crate) const CRATER_RADIUS: f32 = 230.0;
/// How deep the crater is below its rim, in real meters.
const CRATER_DEPTH: f32 = 70.0;

/// The plan of a volcanic island, in reference meters.
pub(crate) struct Volcano {
    /// Top of the old shield volcano.
    pub(crate) summit: Vec2,
    /// Center and radius of the two round lobes the coastline starts from:
    /// the old shield and the young cone.
    lobes: [(Vec2, f32); 2],
    /// Top of the young cone, with the lava lake in its crater.
    pub(crate) cone: Vec2,
    /// Which way the crater spills over: a unit vector from the cone's top.
    pub(crate) breach: Vec2,
    /// The amphitheater valleys: head, bend and mouth of each.
    valleys: [[Vec2; 3]; 3],
    /// Where each valley meets the sea: a cove with a beach.
    coves: [Vec2; 3],
}

impl Volcano {
    /// Plans an island. `jitter(amount)` returns a random offset of up to
    /// `amount` in each direction.
    pub(crate) fn new(jitter: &mut impl FnMut(f32) -> Vec2) -> Self {
        let summit = Vec2::new(-450.0, -350.0) + jitter(150.0);
        let lobes = [
            (summit + Vec2::new(-280.0, 280.0), 2850.0),
            (Vec2::new(1700.0, 1600.0) + jitter(120.0), 1400.0),
        ];
        let cone = lobes[1].0 + Vec2::new(120.0, -60.0) + jitter(80.0);
        // The crater spills away from the old volcano, toward the open sea.
        let breach = (cone - summit).normalize().rotate(Vec2::from_angle(0.35 + jitter(0.15).x));
        let mut coves = [Vec2::ZERO; 3];
        let valleys = [-0.62f32, 0.0, 0.58].map(|turn| {
            let dir = Vec2::from_angle(turn + jitter(0.08).x).rotate(NORTH_EAST);
            let head = summit + dir * (880.0 + jitter(60.0).x);
            let mouth = summit + dir * 2800.0;
            let bend = head.lerp(mouth, 0.5) + dir.perp() * jitter(200.0).x;
            [head, bend, mouth]
        });
        for (cove, valley) in coves.iter_mut().zip(&valleys) {
            let dir = (valley[2] - valley[1]).normalize();
            *cove = valley[2] - dir * 330.0;
        }
        Self { summit, lobes, cone, breach, valleys, coves }
    }

    /// Sea stacks off the windward cliffs: `(center, radius)`.
    pub(crate) fn stacks(&self, jitter: &mut impl FnMut(f32) -> Vec2) -> [(Vec2, f32); 3] {
        [-0.95f32, -0.3, 0.35].map(|turn| {
            let dir = Vec2::from_angle(turn).rotate(NORTH_EAST);
            (self.summit + dir * (2720.0 + jitter(60.0).x), 45.0 + 25.0 * (jitter(0.5).x + 0.5))
        })
    }

    /// Height of the young cone's smooth surface at reference position
    /// `q`, in real meters: a broad shield of recent lava flows.
    fn young_cone(&self, layout: &Layout, q: Vec2) -> f32 {
        let t = ((q - self.cone).length() / 2000.0).min(1.0);
        let flows = 4.0 * fbm(q / 180.0, layout.channel(72), 3);
        0.36 * layout.relief * (1.0 - t).powf(1.3) + flows * (1.0 - t)
    }

    /// How much of the young cone is still covered by fresh lava, which
    /// erosion has not cut into yet: 1 near the top, 0 on its old flanks.
    fn youth(&self, q: Vec2) -> f32 {
        smoothstep(0.65, 0.35, (q - self.cone).length() / 2000.0)
    }

    /// How squarely a reference position faces the trade winds, 0..1.
    fn windward(&self, q: Vec2) -> f32 {
        let facing = |center: Vec2| (q - center).normalize_or_zero().dot(NORTH_EAST);
        smoothstep(-0.05, 0.55, facing(self.summit).max(0.7 * facing(self.cone)))
    }

    /// How much a reference position lies in one of the valley-mouth coves.
    fn cove(&self, q: Vec2) -> f32 {
        self.coves.iter().map(|&c| (-((q - c).length() / 260.0).powi(2)).exp()).fold(0.0, f32::max)
    }

    /// Distance to a valley's axis and progress along it, from the head
    /// (0) to the mouth (1).
    fn valley_distance(q: Vec2, valley: &[Vec2; 3]) -> (f32, f32) {
        let (first, t0) = segment_distance(q, valley[0], valley[1]);
        let (second, t1) = segment_distance(q, valley[1], valley[2]);
        if first < second { (first, 0.5 * t0) } else { (second, 0.5 + 0.5 * t1) }
    }

    /// Signed distance to the shoreline at reference position `q`.
    pub(crate) fn coast(&self, layout: &Layout, q: Vec2) -> Coast {
        let w = warp(q, layout.channel(11), 2600.0, 340.0);
        let [(main, main_radius), (young, young_radius)] = self.lobes;
        let mut inland =
            smax(main_radius - (w - main).length(), young_radius - (w - young).length(), 700.0);
        let broad = fbm(q / 2100.0, layout.channel(13), 3);
        let medium = fbm(q / 760.0, layout.channel(14), 3);
        inland += broad * 380.0 + medium * 190.0 + fbm(q / 240.0, layout.channel(16), 2) * 55.0;
        let cove = self.cove(q);
        inland -= 150.0 * cove;
        let headland = smoothstep(-0.05, 0.15, medium + 0.35 * broad);
        let cliff = smoothstep(0.2, 0.55, self.windward(q)).max(0.65 * headland) * (1.0 - cove);
        let half = REFERENCE_SIZE * 0.5;
        let edge = (half - q.x.abs()).min(half - q.y.abs());
        inland = smin(inland, edge - 450.0 - 60.0 * medium, 120.0);
        Coast { inland, cliff }
    }

    /// Height of the base landform, before erosion, at reference position
    /// `q`, in real meters.
    pub(crate) fn height(&self, layout: &Layout, q: Vec2) -> f32 {
        let coast = self.coast(layout, q);
        let s = layout.scale;
        let relief = layout.relief;
        let d = coast.inland * s;
        let windward = self.windward(q);

        if d <= 0.0 {
            let out = -d;
            // Off the cliffs: straight down into deep water.
            let open = -12.0 * smoothstep(0.0, 30.0, out)
                - (layout.ocean_depth - 12.0) * smoothstep(0.0, 900.0 * s, out).powf(0.6);
            // In the lee: a shallow lagoon behind a reef crest that nearly
            // breaks the surface, then a drop-off.
            let crest_at = (230.0 + 150.0 * (0.5 + 0.5 * fbm(q / 900.0, layout.channel(33), 2))) * s;
            let lagoon = -1.3 * smoothstep(0.0, 20.0, out) - 2.4 * smoothstep(10.0, 110.0 * s, out);
            let past = smoothstep(crest_at - 15.0, crest_at + 25.0, out);
            let drop = -0.8
                - (layout.ocean_depth - 0.8)
                    * smoothstep(crest_at, crest_at + 900.0 * s, out).powf(0.8);
            let crest = 2.6
                * (-((out - crest_at) / (35.0 * s)).powi(2)).exp()
                * (0.8 + 0.4 * fbm(q / 90.0, layout.channel(34), 2));
            let reef_floor = (lagoon + (drop - lagoon) * past + crest).min(-0.35);
            let reef = (1.0 - smoothstep(0.1, 0.4, windward))
                * smoothstep(-0.25, 0.15, fbm(q / 1500.0, layout.channel(35), 2))
                * (1.0 - 0.6 * coast.cliff);
            let floor = open + (reef_floor - open) * reef;
            let ripple = 3.0 * fbm(q / 400.0, layout.channel(32), 3) * smoothstep(100.0, 600.0, out);
            return (floor + ripple).max(layout.islet_height(q));
        }

        // The two volcanoes. The old one's summit has worn into a plateau.
        let shield = (1.0 - ((q - self.summit).length() / 3500.0).min(1.0)).powf(1.35);
        let mut main = 1.2 * relief * shield;
        let plateau = 0.62 * 1.2 * relief;
        if main > plateau {
            main = plateau + 0.18 * (main - plateau);
        }
        let young = self.young_cone(layout, q);
        let mut dome = smax(main, young, 0.09 * relief);
        // Rough amphitheater troughs, for erosion to drain into.
        for valley in &self.valleys {
            let (dist, along) = Self::valley_distance(q, valley);
            let half = 230.0 + 160.0 * along;
            dome *= 1.0 - 0.8 * (-(dist / half).powi(4)).exp();
        }
        // Ease the volcano into the coast: a wall on cliff coasts, a long
        // gentle rise behind the beaches.
        let gentle = smoothstep(0.0, 900.0 * s, d).powf(1.3);
        let abrupt = smoothstep(0.0, 22.0, d);
        let ease = gentle + (abrupt - gentle) * coast.cliff;
        let beach = 0.035 * d.min(70.0) + 0.012 * (d - 70.0).clamp(0.0, 400.0);
        let vertical = relief / 1400.0;
        let lumps = vertical
            * (8.0 + 30.0 * (0.5 + 0.5 * fbm(q / 650.0, layout.channel(20), 4)))
            * smoothstep(20.0, 300.0, d);
        let wq = warp(q, layout.channel(23), 1500.0, 300.0);
        let ridges = 0.06 * relief * ridged(wq / 1100.0, layout.channel(22), 5)
            * smoothstep(100.0, 1200.0, d);
        (beach * (1.0 - coast.cliff) + dome * ease + lumps + ridges).max(layout.islet_height(q))
    }

    /// Cuts the sea cliffs, the amphitheater valleys and the summit crater
    /// into the eroded heights.
    pub(crate) fn reshape(&self, layout: &Layout, heights: &mut [f32], grid: Grid) {
        let n = grid.n;
        let s = layout.scale;
        let vertical = layout.relief / 1400.0;
        // The crater floor lies well below the lowest point of the ground
        // around its rim (once fresh lava has covered it, as below), so that
        // it is a pit wherever the cone's top is.
        let center = self.cone * s;
        let ring = (0..64)
            .map(|k| {
                let angle = k as f32 / 64.0 * std::f32::consts::TAU;
                let at = center + Vec2::from_angle(angle) * CRATER_RADIUS;
                let (gx, gz) = grid.to_grid(at.x, at.y);
                let q = at / s;
                let fresh = self.young_cone(layout, q).max(grid.sample(heights, gx, gz));
                grid.sample(heights, gx, gz) + (fresh - grid.sample(heights, gx, gz)) * self.youth(q)
            })
            .fold(f32::INFINITY, f32::min);
        let crater_floor = ring - CRATER_DEPTH;
        heights.par_chunks_mut(n).enumerate().for_each(|(iz, row)| {
            for (ix, height) in row.iter_mut().enumerate() {
                let (x, z) = grid.world_pos(ix, iz);
                let q = Vec2::new(x, z) / s;
                let mut h = *height;

                // Sea cliffs: the windward coast has retreated, leaving the
                // smaller valleys hanging above the water.
                let cut = smoothstep(0.3, 0.6, self.windward(q)) * (1.0 - self.cove(q));
                if cut > 0.0 && h > -30.0 {
                    let coast = self.coast(layout, q);
                    let retreat = (340.0 + 140.0 * fbm(q / 380.0, layout.channel(70), 2)) * cut;
                    let d = (coast.inland - retreat) * s;
                    if d < 25.0 {
                        let sea = -8.0 - 0.05 * (-d).max(0.0);
                        h = h.min(sea + (h - sea) * smoothstep(0.0, 22.0, d));
                    }
                }

                // Amphitheater valleys: a flat floor and near-vertical
                // walls, with buttresses where the wall wanders.
                for valley in &self.valleys {
                    let (dist, along) = Self::valley_distance(q, valley);
                    let half = 210.0 + 150.0 * along + 45.0 * fbm(q / 160.0, layout.channel(71), 2);
                    let inside = (dist - half) * s;
                    if inside < 0.0 {
                        let floor = vertical * (3.0 + 110.0 * (1.0 - along).powf(1.5));
                        let wall = smoothstep(-45.0, 0.0, inside);
                        h = h.min(floor + (h - floor).max(0.0) * wall);
                    }
                }

                // Fresh lava has buried the young cone's valleys.
                let youth = self.youth(q);
                if youth > 0.0 {
                    h += (self.young_cone(layout, q).max(h) - h) * youth;
                }

                // The summit crater, with a notch in its rim where the lava
                // spills out.
                let from_cone = q - self.cone;
                let r = from_cone.length() * s;
                if r < CRATER_RADIUS * 2.0 {
                    let pit = 1.0 - smoothstep(0.75 * CRATER_RADIUS, CRATER_RADIUS, r);
                    let rim = (-((r - CRATER_RADIUS) / 45.0).powi(2)).exp();
                    let toward = from_cone.normalize_or_zero().dot(self.breach);
                    let notch =
                        smoothstep(0.85, 0.98, toward) * smoothstep(1.8, 0.8, r / CRATER_RADIUS);
                    h += (crater_floor - h).min(0.0) * pit;
                    h += 10.0 * rim - 40.0 * notch * (1.0 - pit);
                }
                *height = h;
            }
        });
    }
}
