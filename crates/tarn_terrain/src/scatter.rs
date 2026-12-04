//! Scattering objects (trees, rocks, shrubs) over the terrain by rule.
//!
//! [`Terrain::scatter`] lays a grid over the region, drops one randomly
//! placed candidate into each grid square, and keeps the candidates that
//! satisfy the [`ScatterRule`]: the right altitude, ground that is not too
//! steep, far enough from water, inside a "clump" of the clustering noise,
//! and not too close to a candidate already kept. Everything is derived
//! from the seed and the candidate's grid square, so the same rule and seed
//! always give the same placements.

use crate::grid::smoothstep;
use crate::noise::{fbm, hash01, seed32};
use crate::terrain::Terrain;
use glam::{Vec2, Vec3};
use rayon::prelude::*;
use std::collections::HashMap;

/// Where objects of one kind may be placed, and how densely.
///
/// ```
/// use tarn_terrain::ScatterRule;
///
/// // Pines: on dry slopes between 30 m and 600 m, in loose groves.
/// let pines = ScatterRule {
///     min_altitude: 30.0,
///     max_altitude: 600.0,
///     max_slope: 35.0_f32.to_radians(),
///     density: 0.01,
///     min_spacing: 4.0,
///     cluster_scale: 250.0,
///     cluster_threshold: 0.45,
///     min_water_distance: 6.0,
///     ..ScatterRule::default()
/// };
/// # let _ = pines;
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ScatterRule {
    /// Lowest ground height in meters above sea level. Default: no limit.
    pub min_altitude: f32,
    /// Highest ground height in meters above sea level. Default: no limit.
    pub max_altitude: f32,
    /// Steepest ground allowed, as an angle from horizontal in radians (see
    /// [`Terrain::slope`]). Default: 90 degrees, no limit.
    pub max_slope: f32,
    /// Objects per square meter where every other condition is met. This
    /// is an upper bound: spacing and clustering thin it out. The number
    /// of candidates tested is `density` times the region's area, so give
    /// dense rules a small [`bounds`](Self::bounds). Default 0.01.
    pub density: f32,
    /// Smallest allowed distance between two objects in meters. Zero
    /// disables the check. Default 0.
    pub min_spacing: f32,
    /// Size in meters of the clumps objects gather in. Zero disables
    /// clustering and scatters evenly. Default 0.
    pub cluster_scale: f32,
    /// How much of the land the clumps leave empty, from 0 (objects
    /// everywhere) to 1 (objects nowhere). Around 0.5 gives clumps and
    /// clearings of similar size. Default 0.5.
    pub cluster_threshold: f32,
    /// Smallest allowed distance from dry ground to the nearest water
    /// (sea, lake or river) in meters. Default 0.
    pub min_water_distance: f32,
    /// Whether objects may stand on ground that is under water (the sea
    /// floor, lake and river beds). Default false.
    pub allow_underwater: bool,
    /// Smallest uniform scale factor given to an object. Default 0.8.
    pub min_scale: f32,
    /// Largest uniform scale factor given to an object. Default 1.2.
    pub max_scale: f32,
    /// Restricts placement to a world-space rectangle, given as its
    /// `(min, max)` corners in `(x, z)`. `None` means the whole map.
    pub bounds: Option<(Vec2, Vec2)>,
}

impl Default for ScatterRule {
    fn default() -> Self {
        Self {
            min_altitude: f32::NEG_INFINITY,
            max_altitude: f32::INFINITY,
            max_slope: std::f32::consts::FRAC_PI_2,
            density: 0.01,
            min_spacing: 0.0,
            cluster_scale: 0.0,
            cluster_threshold: 0.5,
            min_water_distance: 0.0,
            allow_underwater: false,
            min_scale: 0.8,
            max_scale: 1.2,
            bounds: None,
        }
    }
}

/// One object placed by [`Terrain::scatter`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// World position on the ground.
    pub position: Vec3,
    /// Rotation about the vertical axis (yaw) in radians, `0..TAU`.
    pub rotation: f32,
    /// Uniform scale factor.
    pub scale: f32,
    /// Unit normal of the ground at `position`, for tilting the object to
    /// follow the slope.
    pub normal: Vec3,
}

impl Terrain {
    /// Places objects according to `rule`.
    ///
    /// A grid is laid over the region and one randomly placed candidate is
    /// tried per grid square; candidates that satisfy the rule are kept.
    /// The result is in a fixed order (row by row from north to south) and
    /// is the same every time for the same `rule` and `seed`.
    pub fn scatter(&self, rule: &ScatterRule, seed: u64) -> Vec<Placement> {
        if rule.density.is_nan() || rule.density <= 0.0 {
            return Vec::new();
        }
        let half = Vec2::splat(self.desc.world_size * 0.5);
        let (min, max) = match rule.bounds {
            Some((min, max)) => (min.max(-half), max.min(half)),
            None => (-half, half),
        };
        // One candidate per grid square. There is no point testing more
        // candidates than the spacing rule could ever accept.
        let pitch = (1.0 / rule.density.sqrt()).max(rule.min_spacing * 0.7);
        let first = (min / pitch).floor().as_ivec2();
        let last = (max / pitch).floor().as_ivec2();
        let mut placements: Vec<Placement> = (first.y..=last.y)
            .into_par_iter()
            .flat_map_iter(|row| {
                (first.x..=last.x).filter_map(move |column| {
                    let jitter = Vec2::new(
                        hash01(column, row, seed32(seed, 1)),
                        hash01(column, row, seed32(seed, 2)),
                    );
                    let at = (Vec2::new(column as f32, row as f32) + jitter) * pitch;
                    let inside = at.cmpge(min).all() && at.cmple(max).all();
                    (inside && self.accepts(rule, seed, at)).then(|| Placement {
                        position: Vec3::new(at.x, self.height(at.x, at.y), at.y),
                        rotation: hash01(column, row, seed32(seed, 3)) * std::f32::consts::TAU,
                        scale: rule.min_scale
                            + (rule.max_scale - rule.min_scale)
                                * hash01(column, row, seed32(seed, 4)),
                        normal: self.normal(at.x, at.y),
                    })
                })
            })
            .collect();

        if rule.min_spacing > 0.0 {
            // Keep candidates in order, dropping any that crowd one already
            // kept. Buckets are small enough to hold one object each.
            let bucket = rule.min_spacing * std::f32::consts::FRAC_1_SQRT_2;
            let mut kept: HashMap<(i32, i32), Vec2> = HashMap::new();
            placements.retain(|placement| {
                let at = Vec2::new(placement.position.x, placement.position.z);
                let key = (at / bucket).floor().as_ivec2();
                for dz in -2..=2 {
                    for dx in -2..=2 {
                        let near = kept.get(&(key.x + dx, key.y + dz));
                        if near.is_some_and(|other| other.distance(at) < rule.min_spacing) {
                            return false;
                        }
                    }
                }
                kept.insert((key.x, key.y), at);
                true
            });
        }
        placements
    }

    /// Whether the ground at `at` satisfies every condition of `rule`
    /// other than spacing.
    fn accepts(&self, rule: &ScatterRule, seed: u64, at: Vec2) -> bool {
        let height = self.height(at.x, at.y);
        if height < rule.min_altitude || height > rule.max_altitude {
            return false;
        }
        if self.slope(at.x, at.y) > rule.max_slope {
            return false;
        }
        if self.water_height(at.x, at.y).is_some() {
            if !rule.allow_underwater {
                return false;
            }
        } else if rule.min_water_distance > 0.0 {
            let grid = self.grid();
            let (gx, gz) = grid.to_grid(at.x, at.y);
            if grid.sample(&self.shore_distance, gx, gz) < rule.min_water_distance {
                return false;
            }
        }
        if rule.cluster_scale > 0.0 && rule.cluster_threshold > 0.0 {
            // Soft-edged clumps: the chance of keeping a candidate ramps
            // up across the edge of a clump instead of switching on.
            let noise = 0.5 + 0.5 * fbm(at / rule.cluster_scale, seed32(seed, 5), 2);
            let edge = 0.2 + 0.6 * rule.cluster_threshold.min(1.0);
            let chance = smoothstep(edge - 0.05, edge + 0.05, noise);
            let roll = hash01((at.x * 8.0) as i32, (at.y * 8.0) as i32, seed32(seed, 6));
            if roll >= chance {
                return false;
            }
        }
        true
    }
}
