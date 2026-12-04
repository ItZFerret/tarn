//! The world around the geometry: sun and moon, stars, atmosphere, clouds,
//! sea, weather and the state of the ground.
//!
//! Everything here is a plain value the renderer reads each frame. To drive
//! it from a date, a time of day and a weather forecast instead of setting
//! each value by hand, use [`Climate`](crate::Climate).

use tarn_core::math::*;

/// The sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    /// Compass direction the sun is in, in radians: 0 is toward -Z (north),
    /// increasing toward +X (east).
    pub azimuth: f32,
    /// Angle above the horizon in radians. Negative is night.
    pub elevation: f32,
    /// Illuminance on a surface facing the sun, above the atmosphere, in lux.
    pub illuminance: f32,
    /// Color of the sunlight above the atmosphere (linear RGB, about white).
    pub color: Vec3,
    /// Angular radius of the sun's disc in radians. The real sun is 0.267°.
    pub angular_radius: f32,
}

impl Default for Sun {
    fn default() -> Self {
        Self {
            azimuth: 135f32.to_radians(),
            elevation: 38f32.to_radians(),
            illuminance: 120_000.0,
            color: vec3(1.0, 0.98, 0.95),
            angular_radius: 0.267f32.to_radians(),
        }
    }
}

impl Sun {
    /// The unit vector pointing from the ground toward the sun.
    pub fn direction(&self) -> Vec3 {
        let (sin_elevation, cos_elevation) = self.elevation.sin_cos();
        let (sin_azimuth, cos_azimuth) = self.azimuth.sin_cos();
        vec3(cos_elevation * sin_azimuth, sin_elevation, -cos_elevation * cos_azimuth)
    }
}

/// The moon. At night (when the sun is well below the horizon) it takes
/// over from the sun as the light that casts shadows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moon {
    /// Compass direction, as for [`Sun::azimuth`].
    pub azimuth: f32,
    /// Angle above the horizon in radians.
    pub elevation: f32,
    /// Where it is in its cycle: 0 is new moon (dark), 0.5 full, 1 new again.
    pub phase: f32,
    /// Illuminance of the full moon above the atmosphere, in lux. About
    /// 0.3 in reality; the phase scales it down.
    pub full_illuminance: f32,
    /// Angular radius of its disc in radians.
    pub angular_radius: f32,
}

impl Default for Moon {
    fn default() -> Self {
        Self {
            azimuth: 300f32.to_radians(),
            elevation: -20f32.to_radians(),
            phase: 0.5,
            full_illuminance: 0.3,
            angular_radius: 0.26f32.to_radians(),
        }
    }
}

impl Moon {
    /// The unit vector pointing from the ground toward the moon.
    pub fn direction(&self) -> Vec3 {
        Sun { azimuth: self.azimuth, elevation: self.elevation, ..Sun::default() }.direction()
    }

    /// The share of the full moon's light it reflects at its current phase.
    /// The lit part grows with the phase, and a full moon is brighter still
    /// because it reflects best straight back ("opposition surge").
    pub fn brightness(&self) -> f32 {
        let lit = 0.5 - 0.5 * (self.phase * std::f32::consts::TAU).cos();
        lit.powf(2.2)
    }
}

/// Stars, seen once the sky is dark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NightSky {
    /// Brightness of the stars and the Milky Way; 1 is a dark rural sky,
    /// 0 hides them.
    pub star_brightness: f32,
    /// How far the sky has turned about the celestial pole, in radians.
    /// One turn per (sidereal) day.
    pub rotation: f32,
    /// Latitude of the viewer in radians; sets where the celestial pole is.
    pub latitude: f32,
}

impl Default for NightSky {
    fn default() -> Self {
        Self { star_brightness: 1.0, rotation: 0.0, latitude: 47f32.to_radians() }
    }
}

/// What the season and the weather have done to the land: how green it is,
/// how wet, and where the snow lies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surfaces {
    /// How green and full the vegetation is, from 0 (dormant: straw-colored
    /// grass, bare ferns) to 1 (lush early summer).
    pub greenness: f32,
    /// How far autumn colors have come in, from 0 to 1. Turns deciduous
    /// plants and grass golden and brown.
    pub autumn: f32,
    /// Snow cover, from 0 (none) to 1 (deep snow everywhere it can lie),
    /// above [`snow_line`](Self::snow_line).
    pub snow: f32,
    /// Altitude in meters above which snow lies.
    pub snow_line: f32,
    /// How wet every surface is from rain, from 0 (dry) to 1 (streaming).
    pub wetness: f32,
    /// How much of the flat ground is under puddles, from 0 to 1.
    pub puddles: f32,
}

impl Default for Surfaces {
    fn default() -> Self {
        Self {
            greenness: 0.9,
            autumn: 0.0,
            snow: 1.0,
            snow_line: 1250.0,
            wetness: 0.0,
            puddles: 0.0,
        }
    }
}

/// What is falling from the sky, and the wind it falls through.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Precipitation {
    /// Rain intensity, from 0 (none) to 1 (a downpour).
    pub rain: f32,
    /// Snowfall intensity, from 0 (none) to 1 (a blizzard).
    pub snow: f32,
    /// Wind velocity near the ground in meters per second along world X
    /// and Z. Bends falling rain and snow and sways plants.
    pub wind: Vec2,
    /// Brightness of the current lightning flash, from 0 (none) to 1.
    pub lightning: f32,
}

/// Fog and mist hanging near the ground, lit by the sun and moon (it shows
/// shafts of light where they shine through gaps).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    /// How thick the fog is at its base: the share of light it removes per
    /// meter. 0 turns it off; 0.0005 is a light mist, 0.02 a thick fog.
    pub density: f32,
    /// Altitude of the fog's base in meters. Below it the density is full.
    pub base: f32,
    /// How quickly the fog thins out above its base: the height in meters
    /// over which its density falls by a factor of e.
    pub thickness: f32,
}

impl Default for Fog {
    fn default() -> Self {
        Self { density: 0.0, base: 0.0, thickness: 120.0 }
    }
}

/// The air. The defaults describe a clear day on Earth; every value is a
/// multiplier on the real atmosphere, so 1.0 is always "normal".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Atmosphere {
    /// Density of air molecules. More makes the sky a deeper blue overhead
    /// and sunsets redder.
    pub air_density: f32,
    /// Density of haze (dust, moisture). More whitens the horizon, brightens
    /// the glow around the sun and fades distant terrain sooner. 1 is a very
    /// clear day; 3 to 6 is a humid summer afternoon.
    pub haze_density: f32,
    /// Amount of ozone. It tints twilight skies blue; rarely worth changing.
    pub ozone: f32,
    /// How far from the camera, in meters, haze is computed in detail.
    /// Anything farther gets the haze of this distance.
    pub haze_range: f32,
}

impl Default for Atmosphere {
    fn default() -> Self {
        Self { air_density: 1.0, haze_density: 1.5, ozone: 1.0, haze_range: 48_000.0 }
    }
}

/// A layer of volumetric cumulus clouds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clouds {
    /// How much of the sky is cloudy: 0 turns clouds off, 0.3 is scattered
    /// fair-weather cumulus, 0.6 is mostly cloudy, 1 is overcast.
    pub coverage: f32,
    /// How thick the clouds are; 1 is normal. Lower values give thin,
    /// translucent clouds; higher values give dark-bellied ones.
    pub density: f32,
    /// Altitude of the flat cloud bases above sea level, in meters.
    pub base_altitude: f32,
    /// Altitude of the tallest cloud tops above sea level, in meters.
    pub top_altitude: f32,
    /// Wind velocity in meters per second along world X and Z.
    pub wind: Vec2,
}

impl Default for Clouds {
    fn default() -> Self {
        Self {
            coverage: 0.42,
            density: 1.0,
            base_altitude: 1900.0,
            top_altitude: 4300.0,
            wind: vec2(9.0, 4.0),
        }
    }
}

/// The sea: an endless body of water at one level, with wind-driven waves.
///
/// Waves are described the way a sailor would: by the wind that raised them.
/// A light breeze (3 m/s) gives ripples, a fresh breeze (9 m/s) gives
/// whitecaps and one-meter waves, a gale (18 m/s) gives a heavy sea.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ocean {
    /// Whether there is a sea at all.
    pub enabled: bool,
    /// Height of calm water in meters.
    pub sea_level: f32,
    /// Wind speed in meters per second, measured 10 m above the water.
    pub wind_speed: f32,
    /// Compass direction the wind blows toward, in radians: 0 is toward -Z
    /// (north), increasing toward +X (east). Waves travel this way.
    pub wind_direction: f32,
    /// How far the wind has blown over open water, in meters. A longer fetch
    /// gives the same wind time to raise longer, taller waves: 20 km is a
    /// large lake or a sheltered bay, 500 km is open ocean.
    pub fetch: f32,
    /// How sharply waves peak; 0 gives rounded swells, 1 gives pointed
    /// crests. Above about 1.3 crests start to fold over themselves.
    pub choppiness: f32,
    /// How readily breaking crests leave foam; 0 turns foam off.
    pub foam: f32,
    /// How quickly each color of light is absorbed, per meter of water.
    /// Red goes first, which is why deep water looks blue-green.
    pub absorption: Vec3,
    /// The color deep water scatters back toward the surface, as the
    /// fraction of the light falling on it.
    pub scatter: Vec3,
}

impl Default for Ocean {
    fn default() -> Self {
        Self {
            enabled: false,
            sea_level: 0.0,
            wind_speed: 9.0,
            wind_direction: 60f32.to_radians(),
            fetch: 200_000.0,
            choppiness: 1.0,
            foam: 1.0,
            absorption: vec3(0.42, 0.085, 0.045),
            scatter: vec3(0.004, 0.026, 0.042),
        }
    }
}

impl Ocean {
    /// The unit vector along world X and Z that the wind blows toward.
    pub fn wind_vector(&self) -> Vec2 {
        let (sin, cos) = self.wind_direction.sin_cos();
        vec2(sin, -cos)
    }
}

/// Everything about the world that is not geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Environment {
    /// The sun.
    pub sun: Sun,
    /// The moon.
    pub moon: Moon,
    /// The stars.
    pub night_sky: NightSky,
    /// Ground fog and mist.
    pub fog: Fog,
    /// Rain, snow, wind and lightning.
    pub precipitation: Precipitation,
    /// The season and the weather's effect on the land.
    pub surfaces: Surfaces,
    /// The air and its haze.
    pub atmosphere: Atmosphere,
    /// The cloud layer.
    pub clouds: Clouds,
    /// The sea. Off by default.
    pub ocean: Ocean,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sun_direction_follows_azimuth_and_elevation() {
        let noon = Sun { elevation: 90f32.to_radians(), ..Sun::default() };
        assert!(noon.direction().distance(Vec3::Y) < 1e-6);
        let east = Sun { azimuth: 90f32.to_radians(), elevation: 0.0, ..Sun::default() };
        assert!(east.direction().distance(Vec3::X) < 1e-6);
        let north = Sun { azimuth: 0.0, elevation: 0.0, ..Sun::default() };
        assert!(north.direction().distance(Vec3::NEG_Z) < 1e-6);
    }

    #[test]
    fn wind_vector_uses_the_same_compass_as_the_sun() {
        let east = Ocean { wind_direction: 90f32.to_radians(), ..Ocean::default() };
        assert!(east.wind_vector().distance(Vec2::X) < 1e-6);
        let north = Ocean { wind_direction: 0.0, ..Ocean::default() };
        assert!(north.wind_vector().distance(Vec2::NEG_Y) < 1e-6);
    }
}
