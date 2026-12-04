//! Fly-camera controls: WASD to move, right mouse button to look.

use std::collections::HashSet;

use tarn::prelude::*;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

/// Keyboard and mouse state, turned into camera motion once per frame.
pub(crate) struct Controls {
    /// Flying speed in meters per second (`camera.speed`).
    pub(crate) speed: f32,
    /// How many times faster Shift flies (`camera.boost`).
    pub(crate) boost: f32,
    held: HashSet<KeyCode>,
    looking: bool,
    /// Mouse motion accumulated since the last frame, in pixels.
    look_delta: Vec2,
    /// Current speed in meters per second (smoothed).
    velocity: Vec3,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            speed: 6.0,
            boost: 10.0,
            held: HashSet::new(),
            looking: false,
            look_delta: Vec2::ZERO,
            velocity: Vec3::ZERO,
        }
    }
}

impl Controls {    /// Radians of rotation per pixel of mouse movement.
    const SENSITIVITY: f32 = 0.0025;

    pub(crate) fn key(&mut self, key: KeyCode, pressed: bool) {
        if pressed {
            self.held.insert(key);
        } else {
            self.held.remove(&key);
        }
    }

    pub(crate) fn mouse_button(&mut self, button: MouseButton, pressed: bool) {
        if button == MouseButton::Right {
            self.looking = pressed;
        }
    }

    pub(crate) fn mouse_motion(&mut self, dx: f32, dy: f32) {
        if self.looking {
            self.look_delta += vec2(dx, dy);
        }
    }

    /// Forgets all held keys and buttons (the window lost focus).
    pub(crate) fn release_all(&mut self) {
        self.held.clear();
        self.looking = false;
    }

    /// Applies this frame's input to the camera.
    pub(crate) fn update_camera(&mut self, camera: &mut Camera, delta_time: f32) {
        let look = std::mem::take(&mut self.look_delta) * Self::SENSITIVITY;
        camera.yaw -= look.x;
        camera.pitch = (camera.pitch - look.y).clamp(-1.55, 1.55);

        let axis = |positive: KeyCode, negative: KeyCode| {
            f32::from(self.held.contains(&positive)) - f32::from(self.held.contains(&negative))
        };
        let wish = camera.right() * axis(KeyCode::KeyD, KeyCode::KeyA)
            + camera.forward() * axis(KeyCode::KeyW, KeyCode::KeyS)
            + Vec3::Y * axis(KeyCode::KeyE, KeyCode::KeyQ);
        let mut speed = self.speed.max(0.0);
        if self.held.contains(&KeyCode::ShiftLeft) {
            speed *= self.boost.max(1.0);
        }
        if self.held.contains(&KeyCode::ControlLeft) {
            speed *= 0.2;
        }
        // Ease toward the wished velocity so starts and stops are not abrupt.
        let blend = 1.0 - (-delta_time * 12.0).exp();
        self.velocity += (wish.normalize_or_zero() * speed - self.velocity) * blend;
        camera.position += self.velocity * delta_time;
    }
}
