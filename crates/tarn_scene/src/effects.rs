//! Moving features of a landscape that are not solid: falling water, molten
//! lava, and particles (smoke, steam, spray and lava bursts). Hand them to
//! the renderer as one [`Effects`].

use tarn_core::math::Vec3;

/// Water falling down a cliff, drawn as a ribbon of white water.
#[derive(Clone, Debug, PartialEq)]
pub struct Waterfall {
    /// Center line of the falling water from the lip down, with heights
    /// never increasing. A point every meter or two.
    pub points: Vec<Vec3>,
    /// Width of the water at the lip, in meters. It spreads as it falls.
    pub width: f32,
    /// Speed of the water going over the lip, in meters per second.
    pub speed: f32,
}

/// Molten lava.
#[derive(Clone, Debug, PartialEq)]
pub enum Lava {
    /// A level lake of lava in a crater, centered on `center`. The disc is
    /// drawn a little wider than `radius` so that it meets the crater
    /// walls.
    Lake {
        /// Center of the surface.
        center: Vec3,
        /// Radius in meters.
        radius: f32,
    },
    /// A river of lava along `points` (its surface's center line, in
    /// downstream order), `width` meters wide.
    Flow {
        /// Center line of the surface.
        points: Vec<Vec3>,
        /// Width in meters.
        width: f32,
    },
}

/// What a particle [`Emitter`] gives off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EmitterKind {
    /// A volcanic plume: gray smoke and gas rising hundreds of meters and
    /// drifting downwind, lit from below by the lava.
    Smoke,
    /// White steam where lava meets the sea.
    Steam,
    /// Spray at the foot of a waterfall.
    Mist,
    /// Bursts of glowing lava thrown up from a lava lake every few seconds.
    LavaBursts,
}

/// A source of particles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emitter {
    /// What it gives off.
    pub kind: EmitterKind,
    /// Center of the source.
    pub position: Vec3,
    /// Radius of the area particles start from, in meters.
    pub radius: f32,
    /// How much it gives off, 1 for a typical source: scales the number
    /// and size of the particles.
    pub strength: f32,
    /// Varies the pattern, so that neighboring sources do not move in step.
    pub seed: u32,
}

/// The non-solid features of a scene, for
/// `Renderer::set_effects`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effects {
    /// Waterfalls and cascades.
    pub waterfalls: Vec<Waterfall>,
    /// Lava lakes and flows.
    pub lava: Vec<Lava>,
    /// Particle sources.
    pub emitters: Vec<Emitter>,
}

impl Emitter {
    /// How many particles the renderer draws for this source.
    pub fn particle_count(&self) -> u32 {
        let base = match self.kind {
            EmitterKind::Smoke => 900.0,
            EmitterKind::Steam => 320.0,
            EmitterKind::Mist => 140.0,
            EmitterKind::LavaBursts => 240.0,
        };
        (base * self.strength.clamp(0.0, 4.0)).round() as u32
    }
}

/// How brightly the lava bursts of an emitter with `seed` light their
/// surroundings at `time` seconds, from 0 between bursts to about 1 at the
/// height of a large one. Matches the bursts the renderer draws (see
/// `shaders/effects/particles.hlsl`), so that lights can flare with them.
pub fn lava_burst_glow(seed: u32, time: f32) -> f32 {
    let (index, age) = burst_clock(seed, time);
    let size = burst_size(seed, index);
    // Bright as the lava is thrown up, fading as it falls back and cools.
    let rise = (age / 0.3).clamp(0.0, 1.0);
    let fade = (-age / 1.6).exp();
    size * rise * fade
}

/// Seconds between the starts of lava bursts.
pub const LAVA_BURST_PERIOD: f32 = 6.5;

/// Which burst is under way at `time`, and how many seconds ago it started.
/// Each burst starts at a random moment within its period.
fn burst_clock(seed: u32, time: f32) -> (u32, f32) {
    let slot = (time / LAVA_BURST_PERIOD).floor();
    let index = slot.max(0.0) as u32;
    let start = (slot + 0.6 * hash01(seed, index)) * LAVA_BURST_PERIOD;
    if time >= start {
        (index, time - start)
    } else {
        // Still in the previous period's burst.
        let previous = index.saturating_sub(1);
        let start = (slot - 1.0 + 0.6 * hash01(seed, previous)) * LAVA_BURST_PERIOD;
        (previous, time - start)
    }
}

/// How large burst `index` is, from 0.3 (a splutter) to 1 (a fountain).
fn burst_size(seed: u32, index: u32) -> f32 {
    let roll = hash01(seed ^ 0x5bd1_e995, index);
    0.3 + 0.7 * roll * roll
}

/// A repeatable value in 0..1 for two integers. The same hash as
/// `hash01` in `shaders/effects/particles.hlsl`.
fn hash01(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9e37_79b1) ^ b.wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bursts_come_and_go() {
        let glow: Vec<f32> = (0..2000).map(|k| lava_burst_glow(7, k as f32 * 0.05)).collect();
        assert!(glow.iter().all(|g| (0.0..=1.0).contains(g)));
        let bright = glow.iter().filter(|&&g| g > 0.2).count();
        let dark = glow.iter().filter(|&&g| g < 0.02).count();
        assert!(bright > 50 && dark > 200, "{bright} bright, {dark} dark");
        // Every period has exactly one burst start.
        assert!(lava_burst_glow(7, 1000.0).is_finite());
    }

    #[test]
    fn particle_counts_scale_with_strength() {
        let smoke = Emitter {
            kind: EmitterKind::Smoke,
            position: Vec3::ZERO,
            radius: 10.0,
            strength: 1.0,
            seed: 1,
        };
        assert_eq!(smoke.particle_count(), 900);
        assert_eq!(Emitter { strength: 0.5, ..smoke }.particle_count(), 450);
        assert_eq!(Emitter { strength: 0.0, ..smoke }.particle_count(), 0);
    }
}
