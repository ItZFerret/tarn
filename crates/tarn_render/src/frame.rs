//! Per-frame constants shared by every shader.

use bytemuck::{Pod, Zeroable};
use tarn_core::math::*;

/// Mirrors `FrameConstants` in `shaders/core/frame.hlsl`. Field order and
/// sizes must match exactly; everything is a multiple of 16 bytes so there is
/// no hidden padding.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct FrameConstants {
    pub(crate) view_proj: Mat4,
    pub(crate) inv_view_proj: Mat4,
    pub(crate) view_proj_no_jitter: Mat4,
    pub(crate) prev_view_proj_no_jitter: Mat4,
    pub(crate) view: Mat4,
    pub(crate) inv_view: Mat4,
    pub(crate) proj: Mat4,
    pub(crate) inv_proj: Mat4,

    pub(crate) camera_position: Vec4,
    pub(crate) prev_camera_position: Vec4,
    pub(crate) sun_direction: Vec4,
    pub(crate) sun_illuminance: Vec4,
    pub(crate) render_size: Vec4,
    pub(crate) display_size: Vec4,
    pub(crate) jitter: Vec4,

    pub(crate) time: f32,
    pub(crate) delta_time: f32,
    pub(crate) frame_index: u32,
    pub(crate) exposure: f32,

    pub(crate) instance_buffer: u32,
    pub(crate) mesh_buffer: u32,
    pub(crate) material_buffer: u32,
    pub(crate) tlas: u32,

    pub(crate) mip_bias: f32,
    pub(crate) terrain_heights: u32,
    pub(crate) terrain_masks: u32,
    pub(crate) terrain_layers: u32,

    pub(crate) transmittance_lut: u32,
    pub(crate) multiscatter_lut: u32,
    pub(crate) sky_view_lut: u32,
    pub(crate) aerial_volume: u32,

    pub(crate) atmosphere: Vec4,

    pub(crate) cloud_base_noise: u32,
    pub(crate) cloud_detail_noise: u32,
    pub(crate) cloud_shadow_map: u32,
    pub(crate) cloud_environment: u32,

    pub(crate) cloud_layer: Vec4,
    pub(crate) cloud_wind: Vec4,
    pub(crate) cloud_shadow: Vec4,

    pub(crate) ocean: Vec4,
    pub(crate) water_absorption: Vec4,
    pub(crate) water_scatter: Vec4,

    pub(crate) terrain_extent: Vec4,
    pub(crate) terrain_params: Vec4,

    pub(crate) moon_direction: Vec4,
    pub(crate) moon_radiance: Vec4,
    pub(crate) celestial: Vec4,
    pub(crate) night_sky: Vec4,
    pub(crate) season: Vec4,
    pub(crate) weather: Vec4,
    pub(crate) fog: Vec4,
    pub(crate) wind: Vec4,

    pub(crate) inland_water_level: u32,
    pub(crate) light_buffer: u32,
    pub(crate) light_count: u32,
    pub(crate) ripple_heights: u32,
    pub(crate) ripple_window: Vec4,
}

/// `(width, height, 1 / width, 1 / height)`.
pub(crate) fn size_vector(width: u32, height: u32) -> Vec4 {
    vec4(width as f32, height as f32, 1.0 / width as f32, 1.0 / height as f32)
}

/// Converts a photographic exposure value (EV100) into the factor that maps
/// scene luminance in nits to a display-referred value, using the standard
/// saturation-based sensor model.
pub(crate) fn exposure_from_ev100(ev100: f32) -> f32 {
    1.0 / (1.2 * 2f32.powf(ev100))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_the_shader() {
        // 8 matrices, 25 vectors, 6 rows of four 32-bit scalars.
        assert_eq!(size_of::<FrameConstants>(), 8 * 64 + 25 * 16 + 6 * 16);
    }

    #[test]
    fn sunny_sixteen() {
        // EV 15 is a sunlit scene: a 4000-nit diffuse white lands near 0.1.
        let value = 4000.0 * exposure_from_ev100(15.0);
        assert!((0.05..0.2).contains(&value), "{value}");
    }
}
