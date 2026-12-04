//! A heightfield landscape: the ground of an outdoor scene.

use crate::TextureId;

/// How many kinds of ground a [`Landscape`] blends between.
pub const GROUND_KINDS: usize = 8;

/// The kinds of ground a landscape is covered with. The renderer decides
/// where each one appears from the shape of the land (height, steepness) and
/// the landscape's masks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ground {
    /// Open meadow: gentle, dry ground below the tree line.
    Grass = 0,
    /// The floor under trees, where the vegetation mask is high.
    Forest = 1,
    /// Bare rock faces, wherever the ground is steep.
    Cliff = 2,
    /// Loose stones: debris under cliffs and the high ground above the tree
    /// line.
    Scree = 3,
    /// Beaches and the sea floor.
    Sand = 4,
    /// River and lake beds.
    Pebbles = 5,
    /// High, gentle ground above the snow line.
    Snow = 6,
    /// Damp earth along river banks and lake shores.
    Mud = 7,
}

/// One tiling ground texture set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundTextures {
    /// Color (sRGB), with the surface's height (0 low, 1 high) in the alpha
    /// channel. The height makes transitions follow the material: sand fills
    /// the gaps between pebbles before it covers them.
    pub albedo: TextureId,
    /// Tangent-space normal map (OpenGL convention, green up).
    pub normal: TextureId,
    /// Ambient occlusion (R), roughness (G) and metallic (B).
    pub arm: TextureId,
    /// Side length in meters of the square of ground one copy of the
    /// textures covers.
    pub tile_size: f32,
}

/// The textures for one kind of ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundLayer {
    /// Used close to the camera: a detailed, small tile.
    pub near: GroundTextures,
    /// Used far from the camera: a large tile (an aerial scan, for example)
    /// that does not show repetition across a hillside. May be the same
    /// textures as `near` with a larger `tile_size`.
    pub far: GroundTextures,
    /// Multiplies the color of both texture sets (linear RGB): `[1.0; 3]`
    /// leaves them as scanned, a green tint makes a tired lawn lush.
    pub tint: [f32; 3],
}

/// Rivers and lakes on a [`Landscape`].
#[derive(Clone, Debug, PartialEq)]
pub struct InlandWater {
    /// Elevation of the water surface at each height sample in meters, or
    /// [`f32::NEG_INFINITY`] where there is no water.
    pub surface: Vec<f32>,
    /// Velocity of the surface at each height sample in meters per second,
    /// as `[x, z]`.
    pub flow: Vec<[f32; 2]>,
}

/// A square heightfield landscape centered on the world origin.
///
/// Sample `(ix, iz)` is stored at index `iz * resolution + ix` and sits at
/// world position `x = (ix / (resolution - 1) - 0.5) * world_size` (and the
/// same for `z`). `tarn_terrain` generates data in exactly this layout.
#[derive(Clone, Debug, PartialEq)]
pub struct Landscape {
    /// Number of samples along each side.
    pub resolution: u32,
    /// Length of each side in meters.
    pub world_size: f32,
    /// Ground height at each sample in meters above sea level.
    pub heights: Vec<f32>,
    /// Four masks per sample that steer where each kind of ground appears:
    ///
    /// 0. wetness, 0 (dry) to 255 (soaked or under water);
    /// 1. sediment, 0 (bedrock) to 255 (loose material);
    /// 2. distance to the nearest shore: 128 at the waterline, plus two per
    ///    meter on land and minus two per meter under water;
    /// 3. vegetation, 0 (open) to 255 (forest).
    pub masks: Vec<[u8; 4]>,
    /// Textures for each kind of ground, indexed by [`Ground`].
    pub layers: [GroundLayer; GROUND_KINDS],
    /// Altitude in meters above which gentle ground is covered in snow.
    pub snow_line: f32,
    /// Altitude in meters above which grass gives way to stones.
    pub tree_line: f32,
    /// How far from the camera trees are drawn, in meters. Beyond this the
    /// ground itself takes on the color of the forest canopy. Zero disables
    /// the effect.
    pub canopy_distance: f32,
    /// Rivers and lakes, if any.
    pub water: Option<InlandWater>,
}

impl Landscape {
    /// Distance between neighboring samples in meters.
    pub fn cell_size(&self) -> f32 {
        self.world_size / (self.resolution.max(2) - 1) as f32
    }

    /// Encodes a distance to the shore in meters (positive on land) the way
    /// the third mask stores it.
    pub fn encode_shore_distance(meters: f32) -> u8 {
        (128.0 + meters * 2.0).round().clamp(0.0, 255.0) as u8
    }

    /// Checks that every array has one entry per sample.
    pub fn is_consistent(&self) -> bool {
        let samples = (self.resolution as usize).pow(2);
        self.resolution >= 2
            && self.heights.len() == samples
            && self.masks.len() == samples
            && self
                .water
                .as_ref()
                .is_none_or(|water| water.surface.len() == samples && water.flow.len() == samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shore_distance_encoding_is_centered_and_clamped() {
        assert_eq!(Landscape::encode_shore_distance(0.0), 128);
        assert_eq!(Landscape::encode_shore_distance(10.0), 148);
        assert_eq!(Landscape::encode_shore_distance(-500.0), 0);
        assert_eq!(Landscape::encode_shore_distance(500.0), 255);
    }
}
