//! The square sample grid every stage works on, and small image-processing
//! helpers (bilinear sampling, Gaussian blur, smooth upsampling).

use rayon::prelude::*;

/// Offsets to the eight neighbors of a cell: `(dx, dz, distance in cells)`.
pub(crate) const OFFSETS: [(isize, isize, f32); 8] = [
    (1, 0, 1.0),
    (-1, 0, 1.0),
    (0, 1, 1.0),
    (0, -1, 1.0),
    (1, 1, std::f32::consts::SQRT_2),
    (-1, 1, std::f32::consts::SQRT_2),
    (1, -1, std::f32::consts::SQRT_2),
    (-1, -1, std::f32::consts::SQRT_2),
];

/// Size and placement of a square grid of samples covering the whole map.
///
/// Sample `(ix, iz)` is stored at index `iz * n + ix` and sits at world
/// position `(ix * cell - world / 2, iz * cell - world / 2)`, so the world
/// origin is the center of the map.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    /// Samples per side.
    pub(crate) n: usize,
    /// Distance between neighboring samples in meters.
    pub(crate) cell: f32,
    /// Length of the map's side in meters.
    pub(crate) world: f32,
}

impl Grid {
    /// A grid of `n` by `n` samples spanning `world` meters.
    pub(crate) fn new(n: usize, world: f32) -> Self {
        Self { n, cell: world / (n - 1) as f32, world }
    }

    /// Total number of samples.
    pub(crate) fn len(self) -> usize {
        self.n * self.n
    }

    /// World-space `(x, z)` of sample `(ix, iz)`.
    pub(crate) fn world_pos(self, ix: usize, iz: usize) -> (f32, f32) {
        let half = self.world * 0.5;
        (ix as f32 * self.cell - half, iz as f32 * self.cell - half)
    }

    /// World-space `(x, z)` of the sample stored at index `i`.
    pub(crate) fn world_of(self, i: usize) -> (f32, f32) {
        self.world_pos(i % self.n, i / self.n)
    }

    /// Continuous grid coordinates of a world position, clamped to the map.
    pub(crate) fn to_grid(self, x: f32, z: f32) -> (f32, f32) {
        let half = self.world * 0.5;
        let max = (self.n - 1) as f32;
        (((x + half) / self.cell).clamp(0.0, max), ((z + half) / self.cell).clamp(0.0, max))
    }

    /// Index of the sample nearest to a world position.
    pub(crate) fn nearest(self, x: f32, z: f32) -> usize {
        let (gx, gz) = self.to_grid(x, z);
        gz.round() as usize * self.n + gx.round() as usize
    }

    /// Whether sample `i` lies on the outer edge of the map.
    pub(crate) fn is_border(self, i: usize) -> bool {
        let (x, z) = (i % self.n, i / self.n);
        x == 0 || z == 0 || x == self.n - 1 || z == self.n - 1
    }

    /// The up to eight neighbors of sample `i` as `(index, distance in cells)`.
    pub(crate) fn neighbors(self, i: usize) -> impl Iterator<Item = (usize, f32)> {
        let n = self.n as isize;
        let (x, z) = ((i % self.n) as isize, (i / self.n) as isize);
        OFFSETS.iter().filter_map(move |&(dx, dz, dist)| {
            let (nx, nz) = (x + dx, z + dz);
            (nx >= 0 && nz >= 0 && nx < n && nz < n).then_some(((nz * n + nx) as usize, dist))
        })
    }

    /// Bilinear interpolation of `data` at continuous grid coordinates.
    pub(crate) fn sample(self, data: &[f32], gx: f32, gz: f32) -> f32 {
        let max = self.n - 2;
        let x0 = (gx as usize).min(max);
        let z0 = (gz as usize).min(max);
        let (u, v) = (gx - x0 as f32, gz - z0 as f32);
        let i = z0 * self.n + x0;
        let top = data[i] + (data[i + 1] - data[i]) * u;
        let bottom = data[i + self.n] + (data[i + self.n + 1] - data[i + self.n]) * u;
        top + (bottom - top) * v
    }

    /// Calls `visit(index, distance in meters)` for every sample within
    /// `radius` meters of the world position `(x, z)`.
    pub(crate) fn for_each_within(
        self,
        (x, z): (f32, f32),
        radius: f32,
        mut visit: impl FnMut(usize, f32),
    ) {
        let (gx, gz) = self.to_grid(x, z);
        let r = radius / self.cell;
        let max = (self.n - 1) as f32;
        let (x0, x1) = ((gx - r).max(0.0).ceil() as usize, (gx + r).min(max).floor() as usize);
        let (z0, z1) = ((gz - r).max(0.0).ceil() as usize, (gz + r).min(max).floor() as usize);
        for iz in z0..=z1 {
            for ix in x0..=x1 {
                let (wx, wz) = self.world_pos(ix, iz);
                let dist = (wx - x).hypot(wz - z);
                if dist <= radius {
                    visit(iz * self.n + ix, dist);
                }
            }
        }
    }
}

/// Hermite interpolation between 0 and 1 as `x` goes from `edge0` to `edge1`.
/// `edge0` may be greater than `edge1`, which gives a falling ramp.
pub(crate) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth minimum: like `min`, but rounds the crease where `a` and `b`
/// cross over a blend distance of `k`.
pub(crate) fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// Smooth maximum, the mirror image of [`smin`].
pub(crate) fn smax(a: f32, b: f32, k: f32) -> f32 {
    -smin(-a, -b, k)
}

/// Gaussian blur of a square `n` by `n` field. `sigma` is in cells.
pub(crate) fn blur(src: &[f32], n: usize, sigma: f32) -> Vec<f32> {
    let radius = (sigma * 3.0).ceil().max(1.0) as isize;
    let kernel: Vec<f32> =
        (-radius..=radius).map(|k| (-0.5 * (k as f32 / sigma).powi(2)).exp()).collect();
    let norm: f32 = kernel.iter().sum();
    let last = n as isize - 1;
    let pass = |input: &[f32], horizontal: bool| {
        let mut out = vec![0.0f32; input.len()];
        out.par_chunks_mut(n).enumerate().for_each(|(z, row)| {
            for (x, value) in row.iter_mut().enumerate() {
                let mut acc = 0.0;
                for (k, weight) in (-radius..=radius).zip(&kernel) {
                    let (sx, sz) = if horizontal {
                        ((x as isize + k).clamp(0, last) as usize, z)
                    } else {
                        (x, (z as isize + k).clamp(0, last) as usize)
                    };
                    acc += weight * input[sz * n + sx];
                }
                *value = acc / norm;
            }
        });
        out
    };
    pass(&pass(src, true), false)
}

/// Weights of the four samples around a position for Mitchell-Netravali
/// cubic filtering. Smoother than Catmull-Rom, so it does not ring next to
/// sharp valleys.
fn cubic_weights(t: f32) -> [f32; 4] {
    let weight = |x: f32| {
        let x = x.abs();
        if x < 1.0 {
            (7.0 * x * x * x - 12.0 * x * x + 16.0 / 3.0) / 6.0
        } else if x < 2.0 {
            (-7.0 / 3.0 * x * x * x + 12.0 * x * x - 20.0 * x + 32.0 / 3.0) / 6.0
        } else {
            0.0
        }
    };
    [weight(t + 1.0), weight(t), weight(1.0 - t), weight(2.0 - t)]
}

/// Resamples a square field from `n_src` to `n_dst` samples per side with a
/// smooth bicubic filter. Both grids cover the same world area.
pub(crate) fn upsample(src: &[f32], n_src: usize, n_dst: usize) -> Vec<f32> {
    let scale = (n_src - 1) as f32 / (n_dst - 1) as f32;
    let last = n_src as isize - 1;
    let mut out = vec![0.0f32; n_dst * n_dst];
    out.par_chunks_mut(n_dst).enumerate().for_each(|(z, row)| {
        let gz = z as f32 * scale;
        let z0 = gz.floor();
        let wz = cubic_weights(gz - z0);
        for (x, value) in row.iter_mut().enumerate() {
            let gx = x as f32 * scale;
            let x0 = gx.floor();
            let wx = cubic_weights(gx - x0);
            let mut acc = 0.0;
            for (j, weight_z) in wz.iter().enumerate() {
                let sz = (z0 as isize + j as isize - 1).clamp(0, last) as usize;
                for (i, weight_x) in wx.iter().enumerate() {
                    let sx = (x0 as isize + i as isize - 1).clamp(0, last) as usize;
                    acc += weight_z * weight_x * src[sz * n_src + sx];
                }
            }
            *value = acc;
        }
    });
    out
}
