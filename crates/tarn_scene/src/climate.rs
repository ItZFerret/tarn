//! Driving the [`Environment`] from a date, a time of day and the weather.
//!
//! Setting the sun's angle, the cloud cover, the snow line and how wet the
//! ground is by hand works, but nothing ties them together. [`Climate`]
//! does: give it a [`Calendar`] (day of the year, hour, latitude) and a
//! [`Weather`], call [`update`](Climate::update) every frame and
//! [`apply`](Climate::apply) its result to the renderer's environment.
//!
//! ```
//! use tarn_scene::{Calendar, Climate, Environment, Weather};
//!
//! // A late October afternoon, with rain moving in over half a minute.
//! let mut climate = Climate::new(Calendar { day_of_year: 295.0, hour: 15.5, ..Calendar::default() });
//! climate.set_weather(Weather::RAIN, 30.0);
//!
//! let mut environment = Environment::default();
//! for _ in 0..60 {
//!     climate.update(1.0); // one second per frame, for the example
//!     climate.apply(&mut environment, 200.0);
//! }
//! assert!(environment.surfaces.wetness > 0.5);
//! assert!(environment.surfaces.autumn > 0.5);
//! ```
//!
//! The model is a plausible maritime climate in the northern hemisphere,
//! tuned to look right rather than to forecast. At mid latitudes (47° and
//! beyond) it is temperate, with snowy winters and autumn colors; toward
//! the tropics (20° and nearer the equator) it warms into an island climate
//! that is mild all year, evergreen and free of snow below the highest
//! mountains.

use std::f32::consts::{PI, TAU};

use tarn_core::math::*;

use crate::environment::Environment;

/// Days in a year.
const YEAR: f32 = 365.25;
/// Days from one new moon to the next.
const LUNAR_MONTH: f32 = 29.53;
/// How much colder the air gets per meter of altitude, in °C.
const LAPSE_RATE: f32 = 0.0065;
/// Highest the seasonal snow line goes, in meters: some snow survives the
/// summer in the shade of the highest peaks.
const HIGHEST_SNOW_LINE: f32 = 1250.0;

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Where a body with the given declination and hour angle stands in the
/// sky of an observer at `latitude`, as `(azimuth, elevation)` in the
/// convention of [`Sun`](crate::Sun): azimuth 0 is north, increasing
/// toward east.
fn horizontal(latitude: f32, declination: f32, hour_angle: f32) -> (f32, f32) {
    let (sin_lat, cos_lat) = latitude.sin_cos();
    let (sin_dec, cos_dec) = declination.sin_cos();
    let (sin_h, cos_h) = hour_angle.sin_cos();
    let east = -cos_dec * sin_h;
    let north = cos_lat * sin_dec - sin_lat * cos_dec * cos_h;
    let up = sin_lat * sin_dec + cos_lat * cos_dec * cos_h;
    (east.atan2(north), up.clamp(-1.0, 1.0).asin())
}

/// When and where: the date, the time of day and the latitude.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calendar {
    /// Day of the year, from 0 (1 January) to 365. Fractions are fine.
    pub day_of_year: f32,
    /// Local solar time in hours, from 0 (midnight) to 24. The sun is
    /// highest at 12.
    pub hour: f32,
    /// Latitude in radians; positive is north. Default 47°, the latitude
    /// of the Alps.
    pub latitude: f32,
}

impl Default for Calendar {
    fn default() -> Self {
        Self { day_of_year: 172.0, hour: 10.0, latitude: 47f32.to_radians() }
    }
}

impl Calendar {
    /// Moves the clock forward by `hours`, rolling over into the next day
    /// and year.
    pub fn advance(&mut self, hours: f32) {
        let total = self.hour + hours;
        self.hour = total.rem_euclid(24.0);
        self.day_of_year = (self.day_of_year + (total / 24.0).floor()).rem_euclid(YEAR);
    }

    /// Days since 1 January, including the fraction of today that has passed.
    fn days(&self) -> f32 {
        self.day_of_year + self.hour / 24.0
    }

    /// The sun's declination: how far north of the equator it stands
    /// today, in radians (23.4° at the June solstice, -23.4° in December).
    fn sun_declination(&self) -> f32 {
        -23.44f32.to_radians() * (TAU / YEAR * (self.days() + 10.0)).cos()
    }

    /// Where the sun is, as `(azimuth, elevation)` in radians.
    pub fn sun(&self) -> (f32, f32) {
        let hour_angle = (self.hour - 12.0) / 24.0 * TAU;
        horizontal(self.latitude, self.sun_declination(), hour_angle)
    }

    /// The moon's phase: 0 is new moon, 0.5 full moon, 1 new again.
    pub fn moon_phase(&self) -> f32 {
        ((self.days() - 12.0) / LUNAR_MONTH).rem_euclid(1.0)
    }

    /// Where the moon is, as `(azimuth, elevation)` in radians.
    ///
    /// The moon trails the sun around the sky by its phase: a new moon is
    /// next to the sun, a full moon opposite it, rising at sunset and
    /// standing highest at midnight (and highest of all in winter, when
    /// the sun is lowest).
    pub fn moon(&self) -> (f32, f32) {
        let phase = self.moon_phase();
        let hour_angle = (self.hour - 12.0) / 24.0 * TAU - phase * TAU;
        let declination = self.sun_declination() * (phase * TAU).cos();
        horizontal(self.latitude, declination, hour_angle)
    }

    /// How far the starry sky has turned about the celestial pole, in
    /// radians.
    pub fn sky_rotation(&self) -> f32 {
        ((self.hour / 24.0 + self.day_of_year / YEAR) * TAU).rem_euclid(TAU)
    }

    /// How tropical the latitude is: 0 at 47° and further from the
    /// equator, 1 at 20° and nearer.
    pub fn warmth(&self) -> f32 {
        smoothstep(47f32.to_radians(), 20f32.to_radians(), self.latitude.abs())
    }

    /// Average air temperature at sea level on `day` of the year, in °C.
    /// The tropics are warmer and their seasons milder.
    fn mean_temperature(&self, day: f32) -> f32 {
        let warmth = self.warmth();
        9.5 + 14.5 * warmth + (8.5 - 7.0 * warmth) * (TAU * (day - 110.0) / YEAR).sin()
    }

    /// Air temperature at sea level right now in fair weather, in °C:
    /// the seasonal average plus the warmth of the afternoon or the chill
    /// before dawn.
    pub fn sea_level_temperature(&self) -> f32 {
        self.mean_temperature(self.days()) + 4.0 * (TAU * (self.hour - 15.0) / 24.0).cos()
    }

    /// Altitude in meters above which last winter's snow still lies. It
    /// trails the temperature by about a month: snow lingers into spring.
    pub fn seasonal_snow_line(&self) -> f32 {
        let lagged = self.mean_temperature(self.days() - 25.0);
        // In the tropics only the highest volcanoes keep any snow.
        let highest = HIGHEST_SNOW_LINE + 4000.0 * self.warmth();
        ((lagged + 2.0) / LAPSE_RATE).clamp(-50.0, highest)
    }

    /// How green the vegetation is, from 0.2 (winter) to 1 (early summer).
    /// Tropical forest stays green all year.
    pub fn greenness(&self) -> f32 {
        let day = self.days();
        let growing = smoothstep(75.0, 135.0, day) * (1.0 - smoothstep(270.0, 325.0, day));
        // Late summer dries the grass a little.
        let dry = 0.15 * (-((day - 225.0) / 25.0).powi(2)).exp();
        let temperate = 0.2 + 0.8 * growing - dry;
        temperate + (0.95 - temperate) * self.warmth()
    }

    /// How far autumn colors have come in, from 0 to 1. None in the
    /// tropics.
    pub fn autumn(&self) -> f32 {
        let day = self.days();
        smoothstep(250.0, 285.0, day) * (1.0 - smoothstep(310.0, 340.0, day)) * (1.0 - self.warmth())
    }

    /// The astronomical season: "spring", "summer", "autumn" or "winter".
    pub fn season_name(&self) -> &'static str {
        match self.day_of_year {
            day if (79.0..172.0).contains(&day) => "spring",
            day if (172.0..265.0).contains(&day) => "summer",
            day if (265.0..355.0).contains(&day) => "autumn",
            _ => "winter",
        }
    }
}

/// A kind of weather. Use one of the named presets ([`Weather::FAIR`],
/// [`Weather::STORM`], ...), or [`Weather::named`], or set the fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    /// Share of the sky covered by cloud, from 0 to 1.
    pub cloud_coverage: f32,
    /// Thickness of the clouds; 1 is ordinary cumulus, 2 heavy rain clouds.
    pub cloud_density: f32,
    /// Altitude of the cloud base in meters.
    pub cloud_base: f32,
    /// Altitude of the cloud tops in meters.
    pub cloud_top: f32,
    /// How hard it rains or snows, from 0 to 1. Whether it falls as rain
    /// or snow depends on the temperature at each altitude.
    pub precipitation: f32,
    /// Ground fog, from 0 (none) to 1 (thick).
    pub fog: f32,
    /// Haze in the air; 1 is very clear (see
    /// [`Atmosphere::haze_density`](crate::Atmosphere::haze_density)).
    pub haze: f32,
    /// Wind speed near the ground in meters per second.
    pub wind_speed: f32,
    /// Compass direction the wind blows toward, in radians.
    pub wind_direction: f32,
    /// How often lightning strikes, from 0 (never) to 1 (every few seconds).
    pub thunder: f32,
    /// How much warmer (or, if negative, colder) than usual for the date it
    /// is, in °C.
    pub temperature_offset: f32,
}

impl Weather {
    /// A cloudless day with clear air.
    pub const CLEAR: Weather = Weather {
        cloud_coverage: 0.0,
        cloud_density: 1.0,
        cloud_base: 1900.0,
        cloud_top: 4300.0,
        precipitation: 0.0,
        fog: 0.0,
        haze: 1.0,
        wind_speed: 4.0,
        wind_direction: 1.05,
        thunder: 0.0,
        temperature_offset: 1.0,
    };
    /// Scattered fair-weather cumulus. The default.
    pub const FAIR: Weather = Weather {
        cloud_coverage: 0.42,
        haze: 1.5,
        wind_speed: 7.0,
        temperature_offset: 0.0,
        ..Weather::CLEAR
    };
    /// Mostly cloudy, with breaks of sun.
    pub const CLOUDY: Weather = Weather {
        cloud_coverage: 0.66,
        cloud_density: 1.2,
        cloud_base: 1500.0,
        haze: 2.0,
        wind_speed: 9.0,
        temperature_offset: -1.0,
        ..Weather::CLEAR
    };
    /// A grey sky, no sun.
    pub const OVERCAST: Weather = Weather {
        cloud_coverage: 0.93,
        cloud_density: 1.4,
        cloud_base: 1100.0,
        cloud_top: 3200.0,
        haze: 3.0,
        wind_speed: 6.0,
        temperature_offset: -2.0,
        ..Weather::CLEAR
    };
    /// Still air and fog lying in the valleys.
    pub const FOGGY: Weather = Weather {
        cloud_coverage: 0.3,
        cloud_density: 0.8,
        fog: 0.8,
        haze: 4.0,
        wind_speed: 1.0,
        temperature_offset: -2.0,
        ..Weather::CLEAR
    };
    /// Steady rain from a low grey sky.
    pub const RAIN: Weather = Weather {
        cloud_coverage: 0.97,
        cloud_density: 2.0,
        cloud_base: 900.0,
        cloud_top: 3600.0,
        precipitation: 0.65,
        fog: 0.15,
        haze: 4.0,
        wind_speed: 8.0,
        temperature_offset: -3.0,
        ..Weather::CLEAR
    };
    /// A thunderstorm: towering dark clouds, heavy rain, gusts, lightning.
    pub const STORM: Weather = Weather {
        cloud_coverage: 1.0,
        cloud_density: 2.6,
        cloud_base: 700.0,
        cloud_top: 6000.0,
        precipitation: 1.0,
        fog: 0.1,
        haze: 4.0,
        wind_speed: 17.0,
        thunder: 0.8,
        temperature_offset: -4.0,
        ..Weather::CLEAR
    };
    /// Snowfall, cold enough that it settles down to the coast.
    pub const SNOW: Weather = Weather {
        cloud_coverage: 0.95,
        cloud_density: 1.6,
        cloud_base: 800.0,
        cloud_top: 3000.0,
        precipitation: 0.6,
        fog: 0.2,
        haze: 3.5,
        wind_speed: 5.0,
        temperature_offset: -14.0,
        ..Weather::CLEAR
    };

    /// The presets by name, in a sensible order for cycling through them.
    pub const PRESETS: [(&'static str, Weather); 8] = [
        ("clear", Weather::CLEAR),
        ("fair", Weather::FAIR),
        ("cloudy", Weather::CLOUDY),
        ("overcast", Weather::OVERCAST),
        ("rain", Weather::RAIN),
        ("storm", Weather::STORM),
        ("foggy", Weather::FOGGY),
        ("snow", Weather::SNOW),
    ];

    /// The preset called `name` (see [`PRESETS`](Self::PRESETS)).
    pub fn named(name: &str) -> Option<Weather> {
        Self::PRESETS.iter().find(|(preset, _)| preset.eq_ignore_ascii_case(name)).map(|p| p.1)
    }

    /// Weather a fraction `t` of the way from `self` to `other`.
    pub fn lerp(&self, other: &Weather, t: f32) -> Weather {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| a + (b - a) * t;
        // Turn the wind the short way round.
        let turn = (other.wind_direction - self.wind_direction + PI).rem_euclid(TAU) - PI;
        Weather {
            cloud_coverage: mix(self.cloud_coverage, other.cloud_coverage),
            cloud_density: mix(self.cloud_density, other.cloud_density),
            cloud_base: mix(self.cloud_base, other.cloud_base),
            cloud_top: mix(self.cloud_top, other.cloud_top),
            precipitation: mix(self.precipitation, other.precipitation),
            fog: mix(self.fog, other.fog),
            haze: mix(self.haze, other.haze),
            wind_speed: mix(self.wind_speed, other.wind_speed),
            wind_direction: self.wind_direction + turn * t,
            thunder: mix(self.thunder, other.thunder),
            temperature_offset: mix(self.temperature_offset, other.temperature_offset),
        }
    }
}

impl Default for Weather {
    fn default() -> Self {
        Weather::FAIR
    }
}

/// A small, fast, deterministic random number generator (xorshift).
#[derive(Clone, Copy, Debug)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// A climate in motion: the calendar, the weather (changing smoothly from
/// one kind to another), and what the weather has done to the land over
/// time. The model is described at the top of
/// `crates/tarn_scene/src/climate.rs`.
#[derive(Clone, Debug)]
pub struct Climate {
    /// The date and time. Move it forward with [`Calendar::advance`].
    pub calendar: Calendar,
    /// The weather right now (part way through a change, if one is under
    /// way).
    pub weather: Weather,
    /// While set, the weather moves on to another preset by itself, about
    /// every this many seconds.
    pub auto_change: Option<f32>,
    /// While set, the wind blows at this speed (meters per second) toward
    /// this compass direction (radians) whatever the weather, which keeps
    /// changing everything else.
    pub wind_override: Option<(f32, f32)>,
    from: Weather,
    to: Weather,
    progress: f32,
    change_seconds: f32,
    until_auto_change: f32,
    wetness: f32,
    puddles: f32,
    fresh_snow: f32,
    lightning: f32,
    until_lightning: f32,
    rng: Rng,
}

impl Climate {
    /// A climate on `calendar`'s date, in fair weather, with dry ground.
    pub fn new(calendar: Calendar) -> Self {
        Self {
            calendar,
            weather: Weather::FAIR,
            auto_change: None,
            wind_override: None,
            from: Weather::FAIR,
            to: Weather::FAIR,
            progress: 1.0,
            change_seconds: 1.0,
            until_auto_change: 0.0,
            wetness: 0.0,
            puddles: 0.0,
            fresh_snow: 0.0,
            lightning: 0.0,
            until_lightning: 3.0,
            rng: Rng(0x9E37_79B9_7F4A_7C15),
        }
    }

    /// Starts changing the weather to `weather` over `seconds` (0 changes it
    /// at once). The ground stays as wet or snowy as it was and follows the
    /// new weather over time; use [`settle`](Self::settle) to skip that.
    pub fn set_weather(&mut self, weather: Weather, seconds: f32) {
        self.from = self.weather;
        self.to = weather;
        self.progress = 0.0;
        self.change_seconds = seconds.max(1e-3);
    }

    /// Puts the ground straight into the state the current weather leads
    /// to (wet after rain, snow-covered after snow), as if it had been going
    /// on for a long time.
    pub fn settle(&mut self) {
        self.weather = self.to;
        self.progress = 1.0;
        for _ in 0..600 {
            self.update_ground(1.0);
        }
    }

    /// The wind near the ground: speed in meters per second, and the compass
    /// direction it blows toward in radians. The weather's, unless
    /// [`wind_override`](Self::wind_override) is set.
    pub fn wind(&self) -> (f32, f32) {
        self.wind_override.unwrap_or((self.weather.wind_speed, self.weather.wind_direction))
    }

    /// Air temperature at `altitude` meters, in °C.
    pub fn temperature_at(&self, altitude: f32) -> f32 {
        self.calendar.sea_level_temperature() + self.weather.temperature_offset
            - LAPSE_RATE * altitude
    }

    /// Altitude in meters at which the air is at freezing point: above it
    /// precipitation falls as snow.
    pub fn freezing_level(&self) -> f32 {
        (self.calendar.sea_level_temperature() + self.weather.temperature_offset) / LAPSE_RATE
    }

    /// Advances the weather and the state of the ground by `seconds` of
    /// real time. (The calendar is not advanced; that is up to the
    /// application, which decides how fast its days go.)
    pub fn update(&mut self, seconds: f32) {
        let seconds = seconds.max(0.0);
        if let Some(period) = self.auto_change {
            self.until_auto_change -= seconds;
            if self.until_auto_change <= 0.0 && self.progress >= 1.0 {
                self.until_auto_change = period * (0.7 + 0.6 * self.rng.next());
                let current = Weather::PRESETS.iter().position(|(_, w)| *w == self.to);
                let mut next = (self.rng.next() * Weather::PRESETS.len() as f32) as usize;
                if Some(next) == current {
                    next = (next + 1) % Weather::PRESETS.len();
                }
                self.set_weather(Weather::PRESETS[next].1, period * 0.3);
            }
        }
        if self.progress < 1.0 {
            self.progress = (self.progress + seconds / self.change_seconds).min(1.0);
            let t = self.progress * self.progress * (3.0 - 2.0 * self.progress);
            self.weather = self.from.lerp(&self.to, t);
        }
        self.update_ground(seconds);

        // Lightning: a bright flash that flickers and fades in a moment.
        self.lightning *= (-seconds * 9.0).exp();
        if self.weather.thunder > 0.01 {
            self.until_lightning -= seconds * self.weather.thunder;
            if self.until_lightning <= 0.0 {
                self.lightning = 0.6 + 0.4 * self.rng.next();
                self.until_lightning = 1.5 + 9.0 * self.rng.next();
            }
        }
    }

    fn update_ground(&mut self, seconds: f32) {
        // Ground near the coast and in the valleys decides whether the
        // precipitation wets it or snows on it.
        let ground_temperature = self.temperature_at(150.0);
        let raining = self.weather.precipitation * smoothstep(-0.5, 1.5, ground_temperature);
        let snowing = self.weather.precipitation - raining;
        let sunny = 1.0 - self.weather.cloud_coverage;
        let drying = (0.004 + 0.012 * sunny) * seconds;
        self.wetness = (self.wetness + raining * 0.12 * seconds - drying).clamp(0.0, 1.0);
        self.puddles =
            (self.puddles + raining * 0.03 * seconds - drying * 0.4).clamp(0.0, self.wetness);
        let melting = (ground_temperature * 0.004).max(0.0) * seconds;
        self.fresh_snow = (self.fresh_snow + snowing * 0.05 * seconds - melting).clamp(0.0, 1.0);
    }

    /// Writes the sun, moon, stars, clouds, air, wind, sea state, fog,
    /// precipitation and ground state into `environment`. `camera_altitude`
    /// (meters) decides whether the precipitation around the camera is
    /// rain or snow. Other fields are left as they are.
    pub fn apply(&self, environment: &mut Environment, camera_altitude: f32) {
        let calendar = &self.calendar;
        let weather = &self.weather;

        let (azimuth, elevation) = calendar.sun();
        environment.sun.azimuth = azimuth;
        environment.sun.elevation = elevation;
        let (azimuth, elevation) = calendar.moon();
        environment.moon.azimuth = azimuth;
        environment.moon.elevation = elevation;
        environment.moon.phase = calendar.moon_phase();
        environment.night_sky.rotation = calendar.sky_rotation();
        environment.night_sky.latitude = calendar.latitude;

        let (wind_speed, wind_direction) = self.wind();
        let (sin, cos) = wind_direction.sin_cos();
        let wind = vec2(sin, -cos) * wind_speed;
        let clouds = &mut environment.clouds;
        clouds.coverage = weather.cloud_coverage;
        clouds.density = weather.cloud_density;
        clouds.base_altitude = weather.cloud_base;
        clouds.top_altitude = weather.cloud_top.max(weather.cloud_base + 500.0);
        // Wind is stronger aloft.
        clouds.wind = wind * 1.4 + vec2(3.0, 1.0);
        environment.atmosphere.haze_density = weather.haze;
        environment.ocean.wind_speed = wind_speed.max(1.5);
        environment.ocean.wind_direction = wind_direction;

        // Ground fog, plus a morning mist in the valleys on calm, damp days.
        let hour = calendar.hour;
        let dawn = smoothstep(3.5, 6.0, hour) * (1.0 - smoothstep(8.0, 10.5, hour));
        let calm = 1.0 - smoothstep(3.0, 8.0, wind_speed);
        let mist = 0.25 * dawn * calm * (0.4 + 0.6 * self.wetness.max(weather.cloud_coverage));
        let fog = (weather.fog + mist).min(1.0);
        environment.fog.density = 0.006 * fog * fog + 0.0006 * fog;
        environment.fog.base = 0.0;
        environment.fog.thickness = 60.0 + 260.0 * weather.fog;

        let snow_here = 1.0 - smoothstep(-0.5, 1.5, self.temperature_at(camera_altitude));
        let precipitation = &mut environment.precipitation;
        precipitation.rain = weather.precipitation * (1.0 - snow_here);
        precipitation.snow = weather.precipitation * snow_here;
        precipitation.wind = wind;
        precipitation.lightning = self.lightning;

        // Snow: last winter's above the seasonal snow line, plus whatever
        // has fallen recently down to the freezing level.
        let seasonal = calendar.seasonal_snow_line();
        let fresh = smoothstep(0.0, 0.3, self.fresh_snow);
        let fresh_line = (self.freezing_level() - 150.0).max(-50.0).min(seasonal);
        let surfaces = &mut environment.surfaces;
        surfaces.snow_line = seasonal + (fresh_line - seasonal) * fresh;
        surfaces.snow = if fresh > 0.0 { self.fresh_snow.max(0.15) } else { 1.0 };
        surfaces.greenness = calendar.greenness();
        surfaces.autumn = calendar.autumn();
        surfaces.wetness = self.wetness;
        surfaces.puddles = self.puddles;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sun_is_highest_at_noon_in_the_south() {
        let noon = Calendar { hour: 12.0, ..Calendar::default() };
        let (azimuth, elevation) = noon.sun();
        // Midsummer at 47° north: 90 - 47 + 23.4 = 66.4°.
        assert!((elevation.to_degrees() - 66.4).abs() < 0.5, "{}", elevation.to_degrees());
        assert!((azimuth.to_degrees().abs() - 180.0).abs() < 0.5);
        let morning = Calendar { hour: 7.0, ..Calendar::default() };
        let (azimuth, elevation) = morning.sun();
        assert!(azimuth > 0.0 && azimuth < PI, "the morning sun is in the east");
        assert!(elevation > 0.0);
        let midnight = Calendar { hour: 0.0, day_of_year: 355.0, ..Calendar::default() };
        assert!(midnight.sun().1 < -0.5);
    }

    #[test]
    fn a_full_moon_is_opposite_the_sun() {
        let mut calendar = Calendar::default();
        // Find a full moon.
        while (calendar.moon_phase() - 0.5).abs() > 0.02 {
            calendar.advance(6.0);
        }
        calendar.hour = 0.0;
        let (_, sun) = calendar.sun();
        let (_, moon) = calendar.moon();
        assert!(sun < 0.0 && moon > 0.0, "sun {sun}, moon {moon}");
    }

    #[test]
    fn seasons_turn() {
        let at = |day: f32| Calendar { day_of_year: day, ..Calendar::default() };
        assert!(at(180.0).greenness() > 0.9);
        assert!(at(15.0).greenness() < 0.3);
        assert!(at(290.0).autumn() > 0.8);
        assert!(at(180.0).autumn() < 0.01);
        assert!(at(30.0).seasonal_snow_line() < 600.0);
        assert_eq!(at(220.0).seasonal_snow_line(), HIGHEST_SNOW_LINE);
        assert_eq!(at(200.0).season_name(), "summer");
        assert_eq!(at(10.0).season_name(), "winter");
    }

    #[test]
    fn the_tropics_are_warm_all_year() {
        let at = |day: f32| Calendar {
            day_of_year: day,
            hour: 15.0,
            latitude: 20f32.to_radians(),
        };
        for day in [15.0, 120.0, 220.0, 300.0] {
            let calendar = at(day);
            assert!((21.0..30.0).contains(&calendar.sea_level_temperature()), "day {day}");
            assert!(calendar.greenness() > 0.9);
            assert!(calendar.autumn() < 0.01);
            assert!(calendar.seasonal_snow_line() > 3000.0);
        }
        // Temperate latitudes are as before.
        assert_eq!(Calendar::default().warmth(), 0.0);
    }

    #[test]
    fn the_calendar_rolls_over() {
        let mut calendar = Calendar { day_of_year: 364.5, hour: 23.0, ..Calendar::default() };
        calendar.advance(3.0);
        assert!((calendar.hour - 2.0).abs() < 1e-4);
        assert!(calendar.day_of_year < 1.0);
    }

    #[test]
    fn rain_wets_and_snow_whitens() {
        let mut climate = Climate::new(Calendar::default());
        climate.set_weather(Weather::RAIN, 0.0);
        climate.settle();
        let mut environment = Environment::default();
        climate.apply(&mut environment, 100.0);
        assert!(environment.surfaces.wetness > 0.9);
        assert!(environment.precipitation.rain > 0.5);
        assert_eq!(environment.precipitation.snow, 0.0);

        let winter = Calendar { day_of_year: 20.0, ..Calendar::default() };
        let mut climate = Climate::new(winter);
        climate.set_weather(Weather::SNOW, 0.0);
        climate.settle();
        climate.apply(&mut environment, 100.0);
        assert!(environment.precipitation.snow > 0.5);
        assert!(environment.surfaces.snow_line < 100.0, "{}", environment.surfaces.snow_line);
        assert!(environment.surfaces.snow > 0.9);
    }

    #[test]
    fn storms_bring_lightning() {
        let mut climate = Climate::new(Calendar::default());
        climate.set_weather(Weather::STORM, 0.0);
        let mut flashes = 0;
        for _ in 0..2000 {
            climate.update(0.05);
            if climate.lightning > 0.5 {
                flashes += 1;
            }
        }
        assert!(flashes > 0);
    }

    #[test]
    fn the_wind_can_be_set_by_hand() {
        let mut climate = Climate::new(Calendar::default());
        climate.set_weather(Weather::named("storm").unwrap(), 0.0);
        climate.update(1.0);
        let mut environment = Environment::default();
        climate.apply(&mut environment, 0.0);
        assert!(environment.ocean.wind_speed > 10.0);
        climate.wind_override = Some((2.0, std::f32::consts::FRAC_PI_2));
        climate.apply(&mut environment, 0.0);
        assert_eq!(environment.ocean.wind_speed, 2.0);
        assert_eq!(environment.ocean.wind_direction, std::f32::consts::FRAC_PI_2);
        // Blowing toward the east (+x).
        assert!(environment.precipitation.wind.x > 1.99);
        // The rest of the storm carries on.
        assert!(environment.precipitation.rain > 0.5);
    }

    #[test]
    fn weather_changes_smoothly() {
        let mut climate = Climate::new(Calendar::default());
        climate.set_weather(Weather::STORM, 10.0);
        climate.update(5.0);
        let half = climate.weather.cloud_coverage;
        assert!(half > Weather::FAIR.cloud_coverage && half < Weather::STORM.cloud_coverage);
        climate.update(5.0);
        assert_eq!(climate.weather, Weather::STORM);
        assert_eq!(Weather::named("Storm"), Some(Weather::STORM));
    }
}
