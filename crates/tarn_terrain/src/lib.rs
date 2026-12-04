//! Procedural terrain and hydrology generation.
//!
//! Turns a seed and a [`TerrainDesc`] into a [`Terrain`]: a coastal mountain
//! landscape with ridges and eroded valleys, foothills, a river that runs
//! from the mountains through a lake to the sea, beaches and open ocean.
//! Everything runs on the CPU and is deterministic: the same description
//! always produces exactly the same landscape.
//!
//! ```
//! use tarn_terrain::{ScatterRule, Terrain, TerrainDesc};
//!
//! // A small, quick landscape. The defaults (2048 samples per side and
//! // two million raindrops) take around ten seconds instead.
//! let desc = TerrainDesc { resolution: 128, erosion_droplets: 4000, ..TerrainDesc::default() };
//! let terrain = Terrain::generate(&desc);
//!
//! // The map is centered on the origin; heights are meters above the sea.
//! let ground = terrain.height(1000.0, -1000.0);
//! assert!(ground.is_finite());
//! if let Some(surface) = terrain.water_height(-3500.0, 3500.0) {
//!     println!("under water, surface at {surface} m");
//! }
//!
//! // Place some rocks on dry ground.
//! let rocks = terrain.scatter(&ScatterRule { density: 0.0001, ..ScatterRule::default() }, 1);
//! assert!(rocks.iter().all(|rock| rock.position.y >= 0.0));
//! ```
//!
//! # The landscape
//!
//! The layout is art-directed and the same for every seed; the seed changes
//! the shapes within it. On the default 8192 m map, with `+x` east and `+z`
//! south:
//!
//! - The land is an island-like massif. Its **edges always fall into the
//!   sea**, so the boundary of the map is never visible as a wall: a strait
//!   a few hundred meters wide along the north and east edges, and open
//!   ocean filling the south-west third.
//! - A **mountain range** fills the north-east: its crest runs from about
//!   `(200, -3200)` to `(3200, -200)`, and its foothills descend to the
//!   south-west coast.
//! - The **south-west coast** is long and irregular, with bays (beaches),
//!   headlands (cliffs) and a few rocky islets offshore.
//! - The **main river** rises at the foot of the range around
//!   `(1500, -1000)`, flows south-west through a **lake** in the foothills
//!   near the center of the map, and reaches the sea in a bay on the
//!   south-west coast around `(-600, 1000)`.
//!
//! The exact positions shift by a few hundred meters with the seed; read
//! them from [`Terrain::rivers`] and [`Terrain::lakes`].
//!
//! # How it works
//!
//! Real landscapes look the way they do because water shaped them, so the
//! generator imitates that. The stages run in this order:
//!
//! 1. **Base landform**: coastline, sea floor, hills and a ridged-noise
//!    mountain range, as a plain function of position.
//! 2. **Fluvial erosion**: the stream-power law, applied on a coarse grid
//!    and then a finer one. Water gathers into channels and cuts branching
//!    valley networks with sharp ridges between them.
//! 3. **Thermal erosion**: over-steep rock crumbles into scree slopes while
//!    bands of hard rock stay as cliffs.
//! 4. **Hydraulic erosion**: simulated raindrops cut gullies and lay down
//!    sediment at full resolution.
//! 5. **Hydrology**: hollows are filled, every cell gets a flow direction,
//!    and drained area is accumulated to find where rivers run. The main
//!    valley is dammed with a rock bar to hold the lake.
//! 6. **Rivers and lakes**: the main river and its tributaries get smooth
//!    center lines, a water surface that only ever falls on the way to the
//!    sea, and carved channels with banks.
//! 7. **Surface masks**: wetness, sediment and distance to shore, for
//!    blending materials.
//!
//! Design: `docs/design/08-terrain.md`.

mod channel;
mod desc;
mod erosion;
mod falls;
mod flow;
mod fluvial;
mod glacial;
mod grid;
mod hydrology;
mod io;
mod lake;
mod lava;
mod masks;
mod network;
mod noise;
mod river;
mod scatter;
mod shape;
mod terrain;
mod volcano;

#[cfg(test)]
mod tests;

pub use desc::{Landform, SEA_LEVEL, TerrainDesc};
pub use falls::Waterfall;
pub use lake::Lake;
pub use lava::{LavaFlow, Vent};
pub use river::{River, RiverPoint};
pub use scatter::{Placement, ScatterRule};
pub use terrain::Terrain;
