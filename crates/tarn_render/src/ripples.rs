//! Interactive ripples: a small wave simulation on the water around the
//! camera, disturbed by whatever is dropped in (see
//! [`Renderer::drop_into_water`](crate::Renderer::drop_into_water)).
//!
//! A square window of heights, [`WINDOW_METERS`] wide, follows the camera in
//! whole cells and is stepped once a frame by the wave equation
//! (`shaders/water/ripples.hlsl`). The water shaders tilt their normals by
//! its slopes. It is not tied to any particular water: it is a flat sheet of
//! heights the sea, the lakes and the rivers all read where they are.

use bytemuck::{Pod, Zeroable};
use tarn_core::math::*;
use tarn_core::{Handle, Result};
use tarn_rhi::*;

use crate::pipelines::{PipelineId, Pipelines};

/// Cells across the window.
const CELLS: u32 = 512;
/// Width of the window, in meters.
pub(crate) const WINDOW_METERS: f32 = 128.0;
/// How fast ripples spread, in meters per second.
const WAVE_SPEED: f32 = 1.6;
/// Fraction of a ripple's motion that survives one second.
const DAMPING_PER_SECOND: f32 = 0.35;
/// Drops applied in one step; more wait for the next.
const MAX_DROPS: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Pass {
    current: u32,
    previous: u32,
    output: u32,
    cells: u32,
    shift: [i32; 2],
    courant: f32,
    damping: f32,
    drops: [[f32; 4]; MAX_DROPS],
    valid: u32,
    _pad: u32,
    previous_shift: [i32; 2],
}

/// A disturbance waiting to be applied: world xz, radius and depth (m).
#[derive(Clone, Copy)]
struct Drop {
    position: Vec2,
    radius: f32,
    depth: f32,
}

/// The ripple simulation's textures and state.
pub(crate) struct Ripples {
    /// Heights, taking turns: `heights[newest]` is the latest step's.
    heights: [Handle<Texture>; 3],
    newest: usize,
    /// Steps taken so far (up to 2): until then some textures hold nothing.
    steps: u32,
    /// World xz of the window's lowest corner, in whole cells.
    origin: Option<IVec2>,
    /// Cells the window moved in the last step.
    last_shift: IVec2,
    pending: Vec<Drop>,
    pipeline: PipelineId,
}

impl Ripples {
    pub(crate) fn new(device: &mut Device, pipelines: &mut Pipelines) -> Result<Self> {
        let pipeline = pipelines.compute(device, "water/ripples.hlsl")?;
        let mut make = |name: &str| {
            device.create_texture(&TextureDesc::new_2d(
                name,
                CELLS,
                CELLS,
                Format::R32Float,
                TextureUsage::SAMPLED | TextureUsage::STORAGE,
            ))
        };
        let heights = [make("ripples a")?, make("ripples b")?, make("ripples c")?];
        Ok(Self {
            heights,
            newest: 0,
            steps: 0,
            origin: None,
            last_shift: IVec2::ZERO,
            pending: Vec::new(),
            pipeline,
        })
    }

    fn cell_size() -> f32 {
        WINDOW_METERS / CELLS as f32
    }

    /// Queues a disturbance centered on world `position` (xz), `radius`
    /// meters wide, pushing the water `depth` meters down.
    pub(crate) fn drop_at(&mut self, position: Vec2, radius: f32, depth: f32) {
        self.pending.push(Drop { position, radius: radius.max(0.05), depth });
    }

    /// The texture the next [`step`](Self::step) writes, and the window it
    /// will cover around `camera` (xz): `(min x, min z, width, cells)`. For
    /// the frame constants, which are set before the step runs.
    pub(crate) fn next_window(&self, device: &Device, camera: Vec2) -> (u32, Vec4) {
        let origin = Self::window_origin(camera);
        let corner = origin.as_vec2() * Self::cell_size();
        let next = self.heights[(self.newest + 1) % 3];
        (device.texture_srv(next), vec4(corner.x, corner.y, WINDOW_METERS, CELLS as f32))
    }

    fn window_origin(camera: Vec2) -> IVec2 {
        let half = WINDOW_METERS * 0.5;
        ((camera - Vec2::splat(half)) / Self::cell_size()).floor().as_ivec2()
    }

    /// Advances the simulation by `delta_time` seconds with the window
    /// centered on `camera` (xz).
    pub(crate) fn step(
        &mut self,
        device: &mut Device,
        pipelines: &Pipelines,
        camera: Vec2,
        delta_time: f32,
    ) -> Result<()> {
        let origin = Self::window_origin(camera);
        let shift = match self.origin {
            Some(previous) => origin - previous,
            None => IVec2::ZERO,
        };
        self.origin = Some(origin);
        let previous_shift = shift + self.last_shift;
        self.last_shift = shift;
        // The scheme is stable while the wave crosses at most half a cell
        // per step; long frames are simply slowed down.
        let dt = delta_time.clamp(0.0, 1.0 / 30.0);
        let courant = (WAVE_SPEED * dt / Self::cell_size()).powi(2).min(0.45);
        let damping = DAMPING_PER_SECOND.powf(dt);

        let mut drops = [[0.0f32; 4]; MAX_DROPS];
        let corner = origin.as_vec2() * Self::cell_size();
        let count = self.pending.len().min(MAX_DROPS);
        for (slot, drop) in drops.iter_mut().zip(self.pending.drain(..count)) {
            let cell = (drop.position - corner) / Self::cell_size();
            // A drop is a push given in one step: the water keeps sinking
            // until the waves it makes pull it back, about a fifth of the
            // time a wave takes to cross the drop. Scaling the push by the
            // step keeps the dip near `depth` at any frame rate.
            let settle = 0.2 * drop.radius / WAVE_SPEED;
            let push = drop.depth * (dt.max(1.0 / 240.0) / settle).min(1.0);
            tracing::debug!(cell = ?cell, push, "ripple drop");
            *slot = [cell.x, cell.y, drop.radius / Self::cell_size(), push];
        }

        let current = self.heights[self.newest];
        let previous = self.heights[(self.newest + 2) % 3];
        let output = self.heights[(self.newest + 1) % 3];
        let scope = device.begin_scope("Ripples");
        device.read_textures(&[current, previous]);
        device.write_textures(&[output]);
        device.set_pass_constants(&Pass {
            current: device.texture_srv(current),
            previous: device.texture_srv(previous),
            output: device.texture_uav(output, 0),
            cells: CELLS,
            shift: shift.to_array(),
            courant,
            damping,
            drops,
            // Bit 0: the current heights were written; bit 1: the previous.
            valid: match self.steps {
                0 => 0,
                1 => 1,
                _ => 3,
            },
            _pad: 0,
            previous_shift: previous_shift.to_array(),
        })?;
        device.dispatch_2d(pipelines.get(self.pipeline), CELLS, CELLS, 8);
        device.read_textures(&[output]);
        device.end_scope(scope);
        self.newest = (self.newest + 1) % 3;
        self.steps = (self.steps + 1).min(2);
        Ok(())
    }
}
