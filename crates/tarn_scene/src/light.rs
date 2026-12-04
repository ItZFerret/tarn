//! Lights with a position: lamps, lanterns, campfires.
//!
//! The sun and moon light the whole world and are part of the
//! [`Environment`](crate::Environment). These light only what is near them.
//! Give them to the renderer with `Renderer::set_lights`; it picks the lights
//! that matter most to each pixel every frame (ReSTIR), so many lights cost
//! little more than a few.

use tarn_core::math::*;

/// The shape of a spotlight's beam, for [`Light::spot`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// The direction the beam points (normalized when used).
    pub direction: Vec3,
    /// Half-angle in radians inside which the beam is at full strength.
    pub inner_angle: f32,
    /// Half-angle in radians beyond which it gives no light.
    pub outer_angle: f32,
}

/// A light that shines from a small glowing ball.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Center of the glowing ball, in world space.
    pub position: Vec3,
    /// Color as linear RGB; it scales [`intensity`](Self::intensity), so
    /// keep its brightest channel near 1.
    pub color: Vec3,
    /// Luminous intensity in candela: the illuminance in lux one meter away.
    /// A candle is about 1, a 60 W bulb 70, a campfire a few hundred.
    pub intensity: f32,
    /// Radius of the ball in meters. Larger lights cast softer shadows. A
    /// mesh drawn as the light's glowing body should fit inside it, or it
    /// would shadow its own light.
    pub radius: f32,
    /// Distance in meters beyond which the light is ignored. The light
    /// fades out smoothly toward it.
    pub range: f32,
    /// A spotlight's beam, or `None` to shine in every direction.
    pub spot: Option<Spot>,
}

impl Light {
    /// A light shining in every direction, with a range that reaches to
    /// where it is about as bright as a full moon (0.05 lux).
    pub fn point(position: Vec3, color: Vec3, intensity: f32, radius: f32) -> Self {
        Self {
            position,
            color,
            intensity,
            radius,
            range: (intensity.max(0.0) / 0.05).sqrt().max(radius * 2.0),
            spot: None,
        }
    }

    /// The light's color times its intensity: what it shines with.
    pub fn radiant(&self) -> Vec3 {
        self.color * self.intensity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_light_range_reaches_moonlight_level() {
        let light = Light::point(Vec3::ZERO, Vec3::ONE, 80.0, 0.05);
        assert!((light.range - 40.0).abs() < 1e-3);
        assert!((light.intensity / (light.range * light.range) - 0.05).abs() < 1e-4);
        assert_eq!(light.radiant(), Vec3::splat(80.0));
    }
}
