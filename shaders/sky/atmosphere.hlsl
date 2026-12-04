// A physically based model of Earth's atmosphere, after Sebastien Hillaire,
// "A Scalable and Production Ready Sky and Atmosphere Rendering Technique"
// (2020).
//
// Air scatters blue light more than red (Rayleigh scattering), haze scatters
// all colors mostly forward (Mie scattering), and ozone absorbs a little
// orange. Marching a ray through those three media, lit by the sun, produces
// blue skies, pale horizons and red sunsets without any hand-tuned colors.
//
// Marching every pixel would be far too slow, so the expensive parts are
// precomputed into small lookup tables (LUTs):
//
//   transmittance  how much light survives from a point to the edge of the
//                  atmosphere, by altitude and direction      (256 x 64)
//   multiscatter   light that has bounced more than once, by altitude and
//                  sun height                                  (32 x 32)
//   sky view       the whole sky as seen from the camera       (256 x 128)
//   aerial         haze between the camera and what it sees    (32 x 32 x 32)
//
// All distances in this file are in kilometers and measured from the planet's
// center; the world's y = 0 is sea level.
#ifndef TARN_SKY_ATMOSPHERE_HLSL
#define TARN_SKY_ATMOSPHERE_HLSL

#include "core/frame.hlsl"

static const float GROUND_RADIUS = 6360.0;
static const float ATMOSPHERE_RADIUS = 6460.0;
static const float3 GROUND_ALBEDO = float3(0.30, 0.30, 0.30);

// Scattering and absorption coefficients at sea level, per kilometer.
static const float3 RAYLEIGH_SCATTERING = float3(5.802e-3, 13.558e-3, 33.1e-3);
static const float RAYLEIGH_SCALE_HEIGHT = 8.0;
static const float MIE_SCATTERING = 3.996e-3;
static const float MIE_ABSORPTION = 4.40e-3;
static const float MIE_SCALE_HEIGHT = 1.2;
static const float MIE_ANISOTROPY = 0.8;
static const float3 OZONE_ABSORPTION = float3(0.650e-3, 1.881e-3, 0.085e-3);

static const float2 TRANSMITTANCE_LUT_SIZE = float2(256.0, 64.0);
static const float2 MULTISCATTER_LUT_SIZE = float2(32.0, 32.0);
static const float2 SKY_VIEW_LUT_SIZE = float2(256.0, 128.0);
static const float AERIAL_VOLUME_SIZE = 32.0;

// The optical properties of the air at one altitude.
struct Medium
{
    float3 rayleigh;   // Rayleigh scattering coefficient
    float mie;         // Mie scattering coefficient
    float3 scattering; // total scattering
    float3 extinction; // total scattering + absorption
};

Medium sample_medium(float radius)
{
    float altitude = max(radius - GROUND_RADIUS, 0.0);
    float rayleigh_density = exp(-altitude / RAYLEIGH_SCALE_HEIGHT) * g_frame.atmosphere.x;
    float mie_density = exp(-altitude / MIE_SCALE_HEIGHT) * g_frame.atmosphere.y;
    // Ozone sits in a layer centered 25 km up.
    float ozone_density = max(0.0, 1.0 - abs(altitude - 25.0) / 15.0) * g_frame.atmosphere.z;

    Medium medium;
    medium.rayleigh = RAYLEIGH_SCATTERING * rayleigh_density;
    medium.mie = MIE_SCATTERING * mie_density;
    medium.scattering = medium.rayleigh + medium.mie;
    medium.extinction = medium.scattering + MIE_ABSORPTION * mie_density + OZONE_ABSORPTION * ozone_density;
    return medium;
}

float rayleigh_phase(float cos_angle)
{
    return 3.0 / (16.0 * PI) * (1.0 + cos_angle * cos_angle);
}

// Cornette-Shanks phase function: strongly forward-peaked, like haze.
float mie_phase(float cos_angle)
{
    float g = MIE_ANISOTROPY;
    float k = 3.0 / (8.0 * PI) * (1.0 - g * g) / (2.0 + g * g);
    return k * (1.0 + cos_angle * cos_angle) / pow(1.0 + g * g - 2.0 * g * cos_angle, 1.5);
}

// Distance along a ray (starting `radius` from the center, with `mu` the
// cosine of its angle from straight up) to a sphere of radius `sphere`, or a
// negative number if it misses. `nearest` picks the first or second crossing.
float distance_to_sphere(float radius, float mu, float sphere, bool nearest)
{
    float discriminant = radius * radius * (mu * mu - 1.0) + sphere * sphere;
    if (discriminant < 0.0)
        return -1.0;
    float root = sqrt(discriminant);
    return nearest ? -radius * mu - root : -radius * mu + root;
}

bool ray_hits_ground(float radius, float mu)
{
    return mu < 0.0 && radius * radius * (mu * mu - 1.0) + GROUND_RADIUS * GROUND_RADIUS >= 0.0;
}

// How far a ray travels inside the atmosphere before leaving it or hitting
// the ground.
float distance_to_boundary(float radius, float mu)
{
    if (ray_hits_ground(radius, mu))
        return max(distance_to_sphere(radius, mu, GROUND_RADIUS, true), 0.0);
    return max(distance_to_sphere(radius, mu, ATMOSPHERE_RADIUS, false), 0.0);
}

// Distance from the planet's center, in kilometers, of a world-space position.
float atmosphere_radius(float3 world_position)
{
    // Positions are close enough to the origin that the planet's curvature
    // under them does not matter; only altitude does.
    return GROUND_RADIUS + max(world_position.y * 1e-3, 1e-3);
}

// --- Transmittance LUT ------------------------------------------------------
// Parameterized (after Eric Bruneton) so that precision goes where the
// function changes fastest, near the horizon.

float2 transmittance_lut_uv(float radius, float mu)
{
    float h = sqrt(ATMOSPHERE_RADIUS * ATMOSPHERE_RADIUS - GROUND_RADIUS * GROUND_RADIUS);
    float rho = sqrt(max(radius * radius - GROUND_RADIUS * GROUND_RADIUS, 0.0));
    float d = max(distance_to_sphere(radius, mu, ATMOSPHERE_RADIUS, false), 0.0);
    float d_min = ATMOSPHERE_RADIUS - radius;
    float d_max = rho + h;
    float2 uv = float2((d - d_min) / (d_max - d_min), rho / h);
    // Texel centers, so the edges of the table hold the extreme values.
    return (uv * (TRANSMITTANCE_LUT_SIZE - 1.0) + 0.5) / TRANSMITTANCE_LUT_SIZE;
}

void transmittance_lut_params(float2 uv, out float radius, out float mu)
{
    uv = saturate((uv * TRANSMITTANCE_LUT_SIZE - 0.5) / (TRANSMITTANCE_LUT_SIZE - 1.0));
    float h = sqrt(ATMOSPHERE_RADIUS * ATMOSPHERE_RADIUS - GROUND_RADIUS * GROUND_RADIUS);
    float rho = h * uv.y;
    radius = sqrt(rho * rho + GROUND_RADIUS * GROUND_RADIUS);
    float d_min = ATMOSPHERE_RADIUS - radius;
    float d_max = rho + h;
    float d = d_min + uv.x * (d_max - d_min);
    mu = d == 0.0 ? 1.0 : clamp((h * h - rho * rho - d * d) / (2.0 * radius * d), -1.0, 1.0);
}

// Fraction of light that survives the trip from `radius` to the top of the
// atmosphere in direction `mu`. Does not account for the planet being in the
// way; see sun_transmittance.
float3 transmittance_to_top(float radius, float mu)
{
    Texture2D<float4> lut = ResourceDescriptorHeap[g_frame.transmittance_lut];
    return lut.SampleLevel(g_linear_clamp, transmittance_lut_uv(radius, mu), 0.0).rgb;
}

// Fraction of sunlight reaching a point `radius` from the center when the
// sun's direction makes cosine `mu` with straight up. Fades to zero as the
// sun sets behind the horizon.
float3 sun_transmittance(float radius, float mu)
{
    float sin_horizon = GROUND_RADIUS / radius;
    float cos_horizon = -sqrt(max(1.0 - sin_horizon * sin_horizon, 0.0));
    // The sun is a disc, so it sets gradually.
    float radius_angle = g_frame.sun_illuminance.w;
    float visible = smoothstep(-sin_horizon * radius_angle, sin_horizon * radius_angle, mu - cos_horizon);
    return transmittance_to_top(radius, mu) * visible;
}

// --- Multiple scattering LUT -------------------------------------------------

float2 multiscatter_lut_uv(float radius, float sun_mu)
{
    float2 uv = float2(sun_mu * 0.5 + 0.5, (radius - GROUND_RADIUS) / (ATMOSPHERE_RADIUS - GROUND_RADIUS));
    return (saturate(uv) * (MULTISCATTER_LUT_SIZE - 1.0) + 0.5) / MULTISCATTER_LUT_SIZE;
}

// Light scattered more than once, per unit of sun illuminance and per unit
// of scattering coefficient.
float3 multiple_scattering(float radius, float sun_mu)
{
    Texture2D<float4> lut = ResourceDescriptorHeap[g_frame.multiscatter_lut];
    return lut.SampleLevel(g_linear_clamp, multiscatter_lut_uv(radius, sun_mu), 0.0).rgb;
}

// --- Ray marching ------------------------------------------------------------

struct AtmosphereSample
{
    float3 inscatter;     // light scattered toward the eye, per unit of sun illuminance
    float3 transmittance; // fraction of the background that still shows through
};

// Marches from `origin` (kilometers, relative to the planet's center) along
// `direction` for `distance` kilometers in `steps` equal steps, gathering the
// sunlight scattered toward the origin. `offset` (0..1) shifts the sample
// positions inside each step.
AtmosphereSample march_atmosphere(float3 origin, float3 direction, float distance, float3 sun_direction, int steps, float offset)
{
    float cos_sun = dot(direction, sun_direction);
    float phase_rayleigh = rayleigh_phase(cos_sun);
    float phase_mie = mie_phase(cos_sun);

    AtmosphereSample result;
    result.inscatter = 0.0;
    result.transmittance = 1.0;
    float dt = distance / steps;
    for (int i = 0; i < steps; i++)
    {
        float3 position = origin + direction * ((i + offset) * dt);
        float radius = length(position);
        float sun_mu = dot(position, sun_direction) / radius;
        Medium medium = sample_medium(radius);

        float3 sunlight = sun_transmittance(radius, sun_mu);
        float3 scattered = sunlight * (medium.rayleigh * phase_rayleigh + medium.mie * phase_mie)
                         + multiple_scattering(radius, sun_mu) * medium.scattering;

        // Integrate the step analytically, assuming the medium is constant
        // across it; this stays accurate with few steps.
        float3 step_transmittance = exp(-medium.extinction * dt);
        float3 integral = (scattered - scattered * step_transmittance) / max(medium.extinction, 1e-9);
        result.inscatter += result.transmittance * integral;
        result.transmittance *= step_transmittance;
    }
    return result;
}

// --- Sky view LUT -------------------------------------------------------------
// The sky as a panorama around the camera: u is compass direction, v runs
// from straight up (0) through the horizon (0.5) to straight down (1), with
// extra resolution near the horizon where the sky changes fastest.

float2 sky_view_lut_uv(float3 direction, float radius)
{
    float cos_beta = sqrt(max(radius * radius - GROUND_RADIUS * GROUND_RADIUS, 0.0)) / radius;
    float beta = acos(cos_beta);
    float zenith_to_horizon = PI - beta;
    float zenith = acos(clamp(direction.y, -1.0, 1.0));
    float v;
    if (zenith < zenith_to_horizon)
        v = 0.5 * (1.0 - sqrt(1.0 - zenith / zenith_to_horizon));
    else
        v = 0.5 + 0.5 * sqrt(saturate((zenith - zenith_to_horizon) / beta));
    float u = atan2(direction.z, direction.x) / TAU + 0.5;
    // Keep bilinear filtering from mixing the sky half with the ground half.
    float half_texel = 0.5 / SKY_VIEW_LUT_SIZE.y;
    v = v < 0.5 ? clamp(v, half_texel, 0.5 - half_texel) : clamp(v, 0.5 + half_texel, 1.0 - half_texel);
    return float2(u, v);
}

float3 sky_view_lut_direction(float2 uv, float radius)
{
    float cos_beta = sqrt(max(radius * radius - GROUND_RADIUS * GROUND_RADIUS, 0.0)) / radius;
    float beta = acos(cos_beta);
    float zenith_to_horizon = PI - beta;
    float zenith;
    if (uv.y < 0.5)
    {
        float coord = 1.0 - 2.0 * uv.y;
        zenith = zenith_to_horizon * (1.0 - coord * coord);
    }
    else
    {
        float coord = 2.0 * uv.y - 1.0;
        zenith = zenith_to_horizon + beta * coord * coord;
    }
    float azimuth = (uv.x - 0.5) * TAU;
    float sin_zenith = sin(zenith);
    return float3(sin_zenith * cos(azimuth), cos(zenith), sin_zenith * sin(azimuth));
}

#endif
