//! The terrain generator behind the panel's "Terrain generator" window: a
//! recipe the panel edits (the `gen.*` console variables give its starting
//! values), turned into a terrain on a background thread so the scene on
//! screen keeps running, and then loaded like any other scene.

use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use tarn::cvar::{CVar, CVars};
use tarn::terrain::{Landform, Terrain, TerrainDesc};

use crate::scenes::Foliage;

/// Everything the panel lets you choose about a generated scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Recipe {
    /// Coastal (a mountain range and its valleys, temperate forest) or
    /// volcanic (a tropical island with waterfalls and lava).
    pub(crate) landform: Landform,
    /// Which landscape of that kind.
    pub(crate) seed: u64,
    /// Height of the highest summit in meters.
    pub(crate) max_height: f32,
    /// Rivers that reach the sea.
    pub(crate) rivers: u32,
    /// Side streams per river.
    pub(crate) tributaries: u32,
    /// Area of the lake on the main river in square meters (coastal only).
    pub(crate) lake_area: f32,
    /// How much ice-age glaciers carved the mountains, 0 to 2 (coastal only).
    pub(crate) glaciation: f32,
    /// How long rain and rivers wore the land down, as a share of the usual
    /// (0.25 to 2): more cuts deeper valleys and takes longer.
    pub(crate) erosion: f32,
    /// Steepest slope loose ground holds, in radians: lower values leave
    /// gentler, smoother hills.
    pub(crate) slope_limit: f32,
    /// Depth of the open sea in meters.
    pub(crate) ocean_depth: f32,
    /// How thickly the land is planted.
    pub(crate) foliage: Foliage,
    /// Latitude in degrees, which sets the climate: 47 temperate, 20
    /// tropical.
    pub(crate) latitude: f32,
}

impl Recipe {
    /// The built-in island's recipe for `landform`, with another seed.
    pub(crate) fn usual(landform: Landform, seed: u64) -> Self {
        let desc = base(landform);
        Self {
            landform,
            seed,
            max_height: desc.max_height,
            rivers: desc.rivers,
            tributaries: desc.tributaries,
            lake_area: desc.lake_area,
            glaciation: desc.glaciation,
            erosion: 1.0,
            slope_limit: desc.talus_angle,
            ocean_depth: desc.ocean_depth,
            foliage: Foliage::usual(landform),
            latitude: match landform {
                Landform::Volcanic => 20.0,
                _ => 47.0,
            },
        }
    }

    /// The terrain description to generate. Size and resolution stay those
    /// of the built-in islands (8 km at 2048 samples), which is what the
    /// renderer has been tried with.
    pub(crate) fn desc(&self) -> TerrainDesc {
        let base = base(self.landform);
        let erosion = self.erosion.clamp(0.25, 2.0);
        let scaled = |count: u32| (count as f32 * erosion).round() as u32;
        TerrainDesc {
            seed: self.seed,
            max_height: self.max_height.clamp(200.0, 3000.0),
            rivers: self.rivers.clamp(1, 8),
            tributaries: self.tributaries.min(8),
            lake_area: match self.landform {
                Landform::Volcanic => base.lake_area,
                _ => self.lake_area.clamp(0.0, 2_000_000.0),
            },
            glaciation: match self.landform {
                Landform::Volcanic => base.glaciation,
                _ => self.glaciation.clamp(0.0, 2.0),
            },
            fluvial_iterations: scaled(base.fluvial_iterations),
            erosion_droplets: scaled(base.erosion_droplets),
            thermal_iterations: scaled(base.thermal_iterations),
            talus_angle: self.slope_limit.clamp(20f32.to_radians(), 50f32.to_radians()),
            ocean_depth: self.ocean_depth.clamp(20.0, 400.0),
            ..base
        }
    }

    /// A seed picked from the clock.
    pub(crate) fn random_seed() -> u64 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos() as u64);
        // Spread the clock's low bits over a readable range.
        (nanos.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 44) % 100_000
    }
}

/// The description the built-in island of `landform` is generated from.
fn base(landform: Landform) -> TerrainDesc {
    match landform {
        Landform::Volcanic => TerrainDesc::volcanic_island(),
        _ => TerrainDesc::default(),
    }
}

/// The `gen.*` console variables: the recipe the panel starts with. Those
/// left unset take the usual value for the landform.
pub(crate) struct RecipeVars {
    landform: CVar<String>,
    seed: CVar<i64>,
    max_height: CVar<f32>,
    rivers: CVar<i32>,
    tributaries: CVar<i32>,
    lake_area: CVar<f32>,
    glaciation: CVar<f32>,
    erosion: CVar<f32>,
    slope_limit: CVar<f32>,
    ocean_depth: CVar<f32>,
    forest: CVar<f32>,
    undergrowth: CVar<f32>,
    rocks: CVar<f32>,
    tree_line: CVar<f32>,
    latitude: CVar<f32>,
}

impl RecipeVars {
    pub(crate) fn register(cvars: &mut CVars) -> Self {
        let usual = Recipe::usual(Landform::Coastal, 1);
        Self {
            landform: cvars.register(
                "gen.landform",
                String::from("coastal"),
                "Terrain generator: coastal (mountains, temperate forest) or volcanic (tropical, waterfalls, lava)",
            ),
            seed: cvars.register("gen.seed", 1, "Terrain generator: which landscape"),
            max_height: cvars.register(
                "gen.height",
                usual.max_height,
                "Terrain generator: highest summit in meters (200 to 3000)",
            ),
            rivers: cvars.register(
                "gen.rivers",
                usual.rivers as i32,
                "Terrain generator: rivers that reach the sea (1 to 8)",
            ),
            tributaries: cvars.register(
                "gen.tributaries",
                usual.tributaries as i32,
                "Terrain generator: side streams per river (0 to 8)",
            ),
            lake_area: cvars.register(
                "gen.lake",
                usual.lake_area,
                "Terrain generator: lake area in square meters (coastal only)",
            ),
            glaciation: cvars.register(
                "gen.glaciation",
                usual.glaciation,
                "Terrain generator: how much glaciers carved the valleys, 0 to 2 (coastal only)",
            ),
            erosion: cvars.register(
                "gen.erosion",
                usual.erosion,
                "Terrain generator: erosion as a share of the usual, 0.25 to 2",
            ),
            slope_limit: cvars.register(
                "gen.slope_limit",
                usual.slope_limit.to_degrees(),
                "Terrain generator: steepest slope loose ground holds, in degrees (20 to 50)",
            ),
            ocean_depth: cvars.register(
                "gen.ocean_depth",
                usual.ocean_depth,
                "Terrain generator: depth of the open sea in meters",
            ),
            forest: cvars.register(
                "gen.forest",
                1.0,
                "Terrain generator: forest as a share of the usual, 0 to 2",
            ),
            undergrowth: cvars.register(
                "gen.undergrowth",
                1.0,
                "Terrain generator: undergrowth as a share of the usual, 0 to 2",
            ),
            rocks: cvars.register(
                "gen.rocks",
                1.0,
                "Terrain generator: rocks as a share of the usual, 0 to 2",
            ),
            tree_line: cvars.register(
                "gen.tree_line",
                usual.foliage.tree_line,
                "Terrain generator: altitude the forest climbs to, in meters",
            ),
            latitude: cvars.register(
                "gen.latitude",
                usual.latitude,
                "Terrain generator: latitude in degrees (47 temperate, 20 tropical)",
            ),
        }
    }

    /// The recipe the variables describe.
    pub(crate) fn recipe(&self, cvars: &CVars) -> Recipe {
        let landform = match cvars.get(self.landform).as_str() {
            "volcanic" => Landform::Volcanic,
            _ => Landform::Coastal,
        };
        let mut recipe = Recipe::usual(landform, cvars.get(self.seed).max(0) as u64);
        let set = |name: &str| cvars.find(name).is_some_and(|cvar| cvar.is_modified());
        if set("gen.height") {
            recipe.max_height = cvars.get(self.max_height);
        }
        if set("gen.rivers") {
            recipe.rivers = cvars.get(self.rivers).max(1) as u32;
        }
        if set("gen.tributaries") {
            recipe.tributaries = cvars.get(self.tributaries).max(0) as u32;
        }
        if set("gen.lake") {
            recipe.lake_area = cvars.get(self.lake_area);
        }
        if set("gen.glaciation") {
            recipe.glaciation = cvars.get(self.glaciation);
        }
        if set("gen.slope_limit") {
            recipe.slope_limit = cvars.get(self.slope_limit).to_radians();
        }
        if set("gen.ocean_depth") {
            recipe.ocean_depth = cvars.get(self.ocean_depth);
        }
        if set("gen.tree_line") {
            recipe.foliage.tree_line = cvars.get(self.tree_line);
        }
        if set("gen.latitude") {
            recipe.latitude = cvars.get(self.latitude);
        }
        recipe.erosion = cvars.get(self.erosion);
        recipe.foliage.forest = cvars.get(self.forest);
        recipe.foliage.undergrowth = cvars.get(self.undergrowth);
        recipe.foliage.rocks = cvars.get(self.rocks);
        recipe
    }
}

/// A generated terrain and the recipe it came from.
pub(crate) struct Generated {
    pub(crate) recipe: Recipe,
    pub(crate) terrain: Terrain,
}

/// A terrain being generated on a background thread.
pub(crate) struct Generation {
    recipe: Recipe,
    /// The stage the generator is in, for the panel.
    stage: Arc<Mutex<String>>,
    started: Instant,
    thread: JoinHandle<Terrain>,
}

impl Generation {
    pub(crate) fn start(recipe: Recipe) -> std::io::Result<Self> {
        let stage = Arc::new(Mutex::new(String::from("starting")));
        let desc = recipe.desc();
        let progress = Arc::clone(&stage);
        let thread = std::thread::Builder::new().name("terrain generator".into()).spawn(
            move || {
                Terrain::generate_with_progress(&desc, &mut |name| {
                    tracing::info!("terrain: {name}");
                    if let Ok(mut stage) = progress.lock() {
                        name.clone_into(&mut stage);
                    }
                })
            },
        )?;
        Ok(Self { recipe, stage, started: Instant::now(), thread })
    }

    /// What the generator is doing, and for how long it has been at it.
    pub(crate) fn status(&self) -> String {
        let stage = self.stage.lock().map_or_else(|_| String::new(), |stage| stage.clone());
        format!("{stage} ({:.0} s)", self.started.elapsed().as_secs_f32())
    }

    pub(crate) fn finished(&self) -> bool {
        self.thread.is_finished()
    }

    /// The terrain, once [`finished`](Self::finished).
    pub(crate) fn finish(self) -> Result<Generated, String> {
        let seconds = self.started.elapsed().as_secs_f32();
        let terrain =
            self.thread.join().map_err(|_| String::from("the terrain generator failed"))?;
        tracing::info!(seed = self.recipe.seed, seconds, "terrain generated");
        Ok(Generated { recipe: self.recipe, terrain })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_recipe_is_the_built_in_island() {
        assert_eq!(Recipe::usual(Landform::Coastal, 7).desc(), TerrainDesc::default());
        assert_eq!(Recipe::usual(Landform::Volcanic, 3).desc(), TerrainDesc::volcanic_island());
    }

    #[test]
    fn recipes_stay_in_range() {
        let mut recipe = Recipe::usual(Landform::Coastal, 1);
        recipe.max_height = 1.0e6;
        recipe.rivers = 100;
        recipe.erosion = 50.0;
        let desc = recipe.desc();
        assert_eq!(desc.max_height, 3000.0);
        assert_eq!(desc.rivers, 8);
        assert_eq!(desc.erosion_droplets, 4_000_000);
        // Size and resolution are never changed.
        assert_eq!(desc.resolution, TerrainDesc::default().resolution);
        assert_eq!(desc.world_size, TerrainDesc::default().world_size);
    }

    #[test]
    fn unset_variables_follow_the_landform() {
        let mut cvars = CVars::new();
        let vars = RecipeVars::register(&mut cvars);
        cvars.set_from_str("gen.landform", "volcanic").unwrap();
        cvars.set_from_str("gen.forest", "1.5").unwrap();
        let recipe = vars.recipe(&cvars);
        assert_eq!(recipe.landform, Landform::Volcanic);
        assert_eq!(recipe.max_height, TerrainDesc::volcanic_island().max_height);
        assert_eq!(recipe.latitude, 20.0);
        assert_eq!(recipe.foliage.forest, 1.5);
    }
}
