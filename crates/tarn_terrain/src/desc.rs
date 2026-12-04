//! The generation recipe: [`TerrainDesc`].

/// Elevation of the sea surface in meters.
///
/// Every height in this crate is measured from the sea, so this is zero by
/// definition. The renderer draws the ocean as one flat plane at this height.
pub const SEA_LEVEL: f32 = 0.0;

/// Everything the generator needs to know to build a landscape.
///
/// Two descriptions that compare equal always generate bit-identical
/// terrain, on any machine and with any number of threads.
///
/// Start from [`TerrainDesc::default`] and change only what you need:
///
/// ```
/// use tarn_terrain::TerrainDesc;
///
/// let desc = TerrainDesc { seed: 42, resolution: 512, ..TerrainDesc::default() };
/// assert_eq!(desc.sea_level, 0.0);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainDesc {
    /// Selects one landscape out of all possible ones. The overall layout
    /// (mountains in the north-east, ocean in the south-west, one main river
    /// with a lake) is the same for every seed; the seed changes the shapes.
    pub seed: u64,
    /// Number of height samples along each side of the square map. The
    /// generator clamps this to `64..=8192`. Default 2048.
    pub resolution: u32,
    /// Length of each side of the map in meters. Default 8192.
    pub world_size: f32,
    /// Elevation of the highest peak in meters. The finished mountains are
    /// rescaled so that their tallest summit stands at this height.
    /// Default 1400.
    pub max_height: f32,
    /// Elevation of the sea surface. Always [`SEA_LEVEL`] (zero): heights are
    /// defined as meters above the sea, so the generator ignores any other
    /// value and stores zero in the finished [`Terrain`](crate::Terrain).
    pub sea_level: f32,
    /// Depth of the open ocean floor in meters (a positive number).
    /// Default 80.
    pub ocean_depth: f32,
    /// Number of stream-power passes: how long rivers get to cut valleys into
    /// the rising mountains. More passes give deeper, longer valley networks.
    /// Default 60.
    pub fluvial_iterations: u32,
    /// Number of simulated raindrops for fine hydraulic erosion. This is an
    /// absolute budget for the whole map, so scale it with `resolution`
    /// squared. Default 2,000,000 (for 2048 x 2048 samples).
    pub erosion_droplets: u32,
    /// Number of thermal erosion passes, which let over-steep rock crumble
    /// into scree slopes. Default 40.
    pub thermal_iterations: u32,
    /// Steepest slope loose material can hold, in radians. Solid rock is
    /// allowed to stand steeper than this, so cliffs survive. Default 36
    /// degrees.
    pub talus_angle: f32,
    /// Width of the main river near its source in meters. Default 6. The
    /// carved channel is never narrower than three grid cells (12 m at the
    /// default resolution), so smaller values only show on finer grids.
    pub river_source_width: f32,
    /// Width of the main river at its mouth in meters. Default 50.
    pub river_mouth_width: f32,
    /// How many side streams to add to the main river. Default 4.
    pub tributaries: u32,
    /// Area the lake on the main river should have, in square meters. The
    /// generator picks the valley site that comes closest. Default 220,000
    /// (roughly 500 m across).
    pub lake_area: f32,
    /// How strongly ice age glaciers reworked the mountains, from 0 (not
    /// at all: river-cut V-shaped valleys) to 2. Glaciers widen valleys
    /// into U-shaped troughs and scoop bowls out under the peaks. Default 1.
    pub glaciation: f32,
    /// Altitude above which glaciers formed, as a share of `max_height`.
    /// Lower values glaciate more of the land. Default 0.5.
    pub glacier_line: f32,
}

impl Default for TerrainDesc {
    fn default() -> Self {
        Self {
            seed: 7,
            resolution: 2048,
            world_size: 8192.0,
            max_height: 1400.0,
            sea_level: SEA_LEVEL,
            ocean_depth: 80.0,
            fluvial_iterations: 60,
            erosion_droplets: 2_000_000,
            thermal_iterations: 40,
            talus_angle: 36.0_f32.to_radians(),
            river_source_width: 6.0,
            river_mouth_width: 50.0,
            tributaries: 4,
            lake_area: 220_000.0,
            glaciation: 1.0,
            glacier_line: 0.5,
        }
    }
}

impl TerrainDesc {
    /// Distance between neighboring height samples in meters.
    pub fn cell_size(&self) -> f32 {
        self.world_size / (self.resolution.max(2) - 1) as f32
    }

    /// A copy with every field forced into the range the generator supports.
    /// This is the description a generated [`Terrain`](crate::Terrain) stores.
    pub fn sanitized(&self) -> Self {
        Self {
            seed: self.seed,
            resolution: self.resolution.clamp(64, 8192),
            world_size: self.world_size.max(64.0),
            max_height: self.max_height.max(1.0),
            sea_level: SEA_LEVEL,
            ocean_depth: self.ocean_depth.max(1.0),
            fluvial_iterations: self.fluvial_iterations,
            erosion_droplets: self.erosion_droplets,
            thermal_iterations: self.thermal_iterations,
            talus_angle: self.talus_angle.clamp(0.2, 1.3),
            river_source_width: self.river_source_width.max(1.0),
            river_mouth_width: self.river_mouth_width.max(self.river_source_width.max(1.0)),
            tributaries: self.tributaries,
            lake_area: self.lake_area.max(0.0),
            glaciation: self.glaciation.clamp(0.0, 2.0),
            glacier_line: self.glacier_line.clamp(0.1, 1.0),
        }
    }
}
