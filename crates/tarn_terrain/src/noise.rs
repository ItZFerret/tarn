//! Coherent noise: the raw randomness every landform starts from.
//!
//! "Coherent" means nearby points get similar values, so the result looks
//! like rolling hills instead of static. All functions here are pure: the
//! same inputs always give the same output, which is what makes the whole
//! generator repeatable and safe to run on many threads.
//!
//! - [`perlin`] is one smooth layer of bumps about one unit across.
//! - [`fbm`] ("fractal Brownian motion") stacks several layers, each twice as
//!   fine and half as tall as the last, giving detail at every scale.
//! - [`ridged`] folds each layer at zero so that its creases become sharp
//!   crests, and lets the crests carry the finer layers. This is what makes
//!   mountain ridges instead of round hills.
//! - [`warp`] bends the coordinates fed into the other functions so their
//!   features swirl and never line up with the grid.

use glam::Vec2;

/// Scrambles a lattice point and a seed into 32 well-mixed bits.
fn hash(x: i32, z: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x85EB_CA6B)
        ^ (z as u32).wrapping_mul(0xC2B2_AE35)
        ^ seed.wrapping_mul(0x27D4_EB2F);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    h
}

/// A repeatable pseudo-random number in `0..1` for an integer point.
pub(crate) fn hash01(x: i32, z: i32, seed: u32) -> f32 {
    (hash(x, z, seed) >> 8) as f32 / 16_777_216.0
}

/// Folds a 64-bit seed and a channel number into a 32-bit noise seed.
pub(crate) fn seed32(seed: u64, channel: u32) -> u32 {
    hash(seed as u32 as i32, (seed >> 32) as u32 as i32, channel)
}

/// Sixteen evenly spaced unit vectors used as lattice gradients.
const GRADIENTS: [(f32, f32); 16] = {
    /// Cosine of 45 degrees.
    const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
    /// Cosine of 22.5 degrees.
    const C: f32 = 0.923_879_5;
    /// Sine of 22.5 degrees.
    const S: f32 = 0.382_683_43;
    [
        (1.0, 0.0),
        (C, S),
        (D, D),
        (S, C),
        (0.0, 1.0),
        (-S, C),
        (-D, D),
        (-C, S),
        (-1.0, 0.0),
        (-C, -S),
        (-D, -D),
        (-S, -C),
        (0.0, -1.0),
        (S, -C),
        (D, -D),
        (C, -S),
    ]
};

/// Classic gradient ("Perlin") noise. Returns roughly `-1..1`, zero on
/// average, with features about one unit across.
pub(crate) fn perlin(x: f32, z: f32, seed: u32) -> f32 {
    let (x0, z0) = (x.floor(), z.floor());
    let (fx, fz) = (x - x0, z - z0);
    let (ix, iz) = (x0 as i32, z0 as i32);
    let corner = |dx: i32, dz: i32| {
        let (gx, gz) = GRADIENTS[(hash(ix + dx, iz + dz, seed) >> 28) as usize];
        gx * (fx - dx as f32) + gz * (fz - dz as f32)
    };
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v) = (fade(fx), fade(fz));
    let (c00, c10, c01, c11) = (corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1));
    let top = c00 + (c10 - c00) * u;
    let bottom = c01 + (c11 - c01) * u;
    (top + (bottom - top) * v) * 1.414
}

/// Moves to the next finer octave: doubles the frequency and rotates the
/// domain so the lattices of different octaves never line up.
fn next_octave(p: Vec2) -> Vec2 {
    Vec2::new(0.8 * p.x - 0.6 * p.y, 0.6 * p.x + 0.8 * p.y) * 2.03 + Vec2::new(17.3, -9.1)
}

/// Fractal Brownian motion: `octaves` layers of [`perlin`], each twice as
/// fine and half as strong as the one before. Returns roughly `-1..1`.
pub(crate) fn fbm(mut p: Vec2, seed: u32, octaves: u32) -> f32 {
    let (mut sum, mut amplitude, mut norm) = (0.0, 1.0, 0.0);
    for octave in 0..octaves {
        sum += amplitude * perlin(p.x, p.y, seed.wrapping_add(octave));
        norm += amplitude;
        amplitude *= 0.5;
        p = next_octave(p);
    }
    sum / norm
}

/// Ridged multifractal noise in `0..1`, with sharp crests near 1.
///
/// Each layer is folded (`1 - |noise|`) so its zero crossings become ridges,
/// and each finer layer is scaled by the one above it, so detail piles up on
/// the crests while the hollows between them stay smooth.
pub(crate) fn ridged(mut p: Vec2, seed: u32, octaves: u32) -> f32 {
    let (mut sum, mut amplitude, mut norm, mut weight) = (0.0, 1.0, 0.0, 1.0);
    for octave in 0..octaves {
        let crest = (1.0 - 1.6 * perlin(p.x, p.y, seed.wrapping_add(octave)).abs()).max(0.0);
        let signal = crest * crest * weight;
        weight = (signal * 2.0).clamp(0.0, 1.0);
        sum += amplitude * signal;
        norm += amplitude;
        amplitude *= 0.5;
        p = next_octave(p);
    }
    sum / norm
}

/// Domain warping: returns `p` pushed sideways by up to about `strength`
/// units, by an amount that varies smoothly over `scale` units.
pub(crate) fn warp(p: Vec2, seed: u32, scale: f32, strength: f32) -> Vec2 {
    let q = p / scale;
    let offset = Vec2::new(fbm(q, seed, 3), fbm(q + Vec2::new(31.7, -17.3), seed ^ 0x9E37, 3));
    p + offset * strength
}

/// A tiny repeatable random number generator (SplitMix64) for places that
/// need a stream of numbers instead of a value per point.
pub(crate) struct Rng(u64);

impl Rng {
    /// A generator whose stream depends on both `seed` and `stream`.
    pub(crate) fn new(seed: u64, stream: u64) -> Self {
        Self(seed ^ stream.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(0xD1B5_4A32_D192_ED03))
    }

    /// The next 64 random bits.
    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// The next random number in `0..1`.
    pub(crate) fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / 16_777_216.0
    }
}
