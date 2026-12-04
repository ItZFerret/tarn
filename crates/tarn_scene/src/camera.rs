//! The camera.

use tarn_core::math::*;

/// A perspective camera.
///
/// Tarn is right-handed with Y up; a camera with zero yaw and pitch looks down
/// the negative Z axis. Depth is reversed with an infinite far plane: the near
/// plane maps to depth 1 and infinitely far to depth 0, which keeps precision
/// even across a landscape many kilometers deep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Position in world space, in meters.
    pub position: Vec3,
    /// Rotation about the Y axis in radians. Positive turns left.
    pub yaw: f32,
    /// Rotation up (positive) or down in radians, limited to just under 90°.
    pub pitch: f32,
    /// Vertical field of view in radians.
    pub fov_y: f32,
    /// Distance to the near plane in meters.
    pub near: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self { position: Vec3::ZERO, yaw: 0.0, pitch: 0.0, fov_y: 60f32.to_radians(), near: 0.1 }
    }
}

impl Camera {
    /// A camera at `position` looking at `target`.
    pub fn looking_at(position: Vec3, target: Vec3) -> Self {
        let mut camera = Self { position, ..Self::default() };
        camera.look_at(target);
        camera
    }

    /// Turns the camera to face `target`.
    pub fn look_at(&mut self, target: Vec3) {
        let direction = (target - self.position).normalize_or(Vec3::NEG_Z);
        self.yaw = (-direction.x).atan2(-direction.z);
        self.pitch = direction.y.clamp(-1.0, 1.0).asin();
    }

    /// The camera's orientation.
    pub fn rotation(&self) -> Quat {
        let limit = 89.9f32.to_radians();
        Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(self.pitch.clamp(-limit, limit))
    }

    /// The unit vector the camera looks along.
    pub fn forward(&self) -> Vec3 {
        self.rotation() * Vec3::NEG_Z
    }

    /// The unit vector to the camera's right.
    pub fn right(&self) -> Vec3 {
        self.rotation() * Vec3::X
    }

    /// World space to view space.
    pub fn view(&self) -> Mat4 {
        Mat4::from_rotation_translation(self.rotation(), self.position).inverse()
    }

    /// View space to clip space for a target with the given aspect ratio
    /// (width / height).
    pub fn projection(&self, aspect: f32) -> Mat4 {
        // Right-handed, reversed depth in 0..1, infinite far plane.
        let focal = 1.0 / (self.fov_y * 0.5).tan();
        Mat4::from_cols(
            vec4(focal / aspect, 0.0, 0.0, 0.0),
            vec4(0.0, focal, 0.0, 0.0),
            vec4(0.0, 0.0, 0.0, -1.0),
            vec4(0.0, 0.0, self.near, 0.0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_at_points_forward_at_the_target() {
        let camera = Camera::looking_at(vec3(1.0, 2.0, 3.0), vec3(-4.0, 0.5, 9.0));
        let expected = (vec3(-4.0, 0.5, 9.0) - vec3(1.0, 2.0, 3.0)).normalize();
        assert!(camera.forward().distance(expected) < 1e-5, "{:?}", camera.forward());
    }

    #[test]
    fn depth_is_reversed_and_infinite() {
        let camera = Camera { near: 0.5, ..Camera::default() };
        let projection = camera.projection(16.0 / 9.0);
        let near = projection.project_point3(vec3(0.0, 0.0, -0.5));
        let far = projection.project_point3(vec3(0.0, 0.0, -1.0e7));
        assert!((near.z - 1.0).abs() < 1e-6);
        assert!(far.z > 0.0 && far.z < 1e-6);
    }

    #[test]
    fn view_moves_the_camera_to_the_origin() {
        let camera = Camera::looking_at(vec3(5.0, 1.0, -2.0), vec3(0.0, 0.0, 0.0));
        assert!(camera.view().transform_point3(camera.position).length() < 1e-5);
        // The target ends up straight ahead: on the negative Z axis.
        let target = camera.view().transform_point3(Vec3::ZERO);
        assert!(target.x.abs() < 1e-4 && target.y.abs() < 1e-4 && target.z < 0.0);
    }
}
