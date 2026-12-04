// Clouds in the reference path tracer: paths enter the cloud volume, are
// scattered inside it, and leave it, instead of seeing the real-time cloud
// layer composited over the image. The density is the real-time model's
// (clouds/clouds.hlsl), so the two can be compared directly.
//
// It is a path tracer's estimate with two shortcuts, both shared with the
// real-time clouds:
//
//   - where a path collides with a droplet is found by marching the density
//     in steps and solving for the distance at which a random optical depth
//     is used up (rather than by unbiased delta tracking, which would need a
//     bound on the density over the whole 90 km layer);
//   - the sunlight reaching a collision point is dimmed by the clouds'
//     coarse six-sample estimate toward the sun (cloud_sun_optical_depth).
//
// Light that scatters many times, which makes clouds white, is followed
// explicitly, up to CLOUD_MAX_EVENTS scatterings per path; a path that
// reaches that many ends there, which darkens the thickest clouds a little.
// (Letting it carry on as if there were no more cloud would be worse: it
// would escape to the blue sky.)
#ifndef TARN_REFERENCE_CLOUD_PATH_HLSL
#define TARN_REFERENCE_CLOUD_PATH_HLSL

#include "clouds/clouds.hlsl"

// Fraction of the light a droplet scatters rather than absorbs.
static const float CLOUD_ALBEDO = 0.99;
// Most scattering events one path follows; more would darken thick clouds
// less, at a higher cost per sample. (Bounded so that one sample of the
// whole frame stays well inside the GPU's time limit.)
static const uint CLOUD_MAX_EVENTS = 48;
// Most fine steps one search for a collision takes.
static const uint CLOUD_MAX_STEPS = 160;

// Extinction (per meter) of the clouds at `position`.
float cloud_extinction(float3 position)
{
    return cloud_density(position, true) * CLOUD_EXTINCTION * g_frame.cloud_layer.w;
}

// Looks for where a ray from `origin` along `direction` first collides with
// a cloud droplet before `t_max`. Returns true and the distance if it does.
bool sample_cloud_collision(float3 origin, float3 direction, float t_max, inout Rng rng, out float t_hit)
{
    t_hit = t_max;
    float t_start, t_end;
    if (g_frame.cloud_layer.z <= 0.0 || g_frame.cloud_layer.w <= 0.0)
        return false;
    if (!cloud_layer_span(origin, direction, t_start, t_end))
        return false;
    t_end = min(t_end, t_max);
    if (t_end <= t_start)
        return false;

    // The optical depth the ray gets through before it collides.
    float target = -log(max(1.0 - rng_next(rng), 1e-7));
    float fine = clamp((t_end - t_start) / 128.0, 30.0, 200.0);
    float coarse = fine * 4.0;
    float t = t_start + rng_next(rng) * fine;
    float depth = 0.0;
    // How far fine steps have counted the density: the coarse search must
    // not back up before it, or eroded edges (where the cheap density says
    // cloud and the detailed one says air) would be walked again and again.
    float walked = t_start;
    uint empty = 3;
    uint fine_steps = 0;
    for (uint i = 0; i < CLOUD_MAX_STEPS * 2 && t < t_end && fine_steps < CLOUD_MAX_STEPS; i++)
    {
        if (empty >= 3)
        {
            // In clear air: look ahead with long steps and the cheap density.
            if (cloud_density(origin + direction * t, false) > 0.0)
            {
                t = max(t - coarse, walked);
                empty = 0;
            }
            else
            {
                t += coarse;
            }
            continue;
        }
        float segment = min(fine, t_end - t);
        float extinction = cloud_extinction(origin + direction * (t + 0.5 * segment));
        fine_steps++;
        if (extinction > 0.0)
        {
            empty = 0;
            if (depth + extinction * segment >= target)
            {
                t_hit = t + (target - depth) / extinction;
                return true;
            }
            depth += extinction * segment;
        }
        else
        {
            empty++;
        }
        t += segment;
        walked = t;
    }
    return false;
}

// The clouds' phase function: mostly forward, partly back (the same blend
// of two Henyey-Greenstein lobes the real-time clouds use for light that
// scattered once). `cos_angle` is between the directions light travels in
// before and after.
float cloud_phase(float cos_angle)
{
    return lerp(henyey_greenstein(cos_angle, -0.25), henyey_greenstein(cos_angle, 0.8), 0.65);
}

// A direction scattered off `direction` with the probability density of
// one Henyey-Greenstein lobe of eccentricity `g`.
float3 sample_henyey_greenstein(float3 direction, float g, float2 u)
{
    float cos_theta;
    if (abs(g) < 1e-3)
    {
        cos_theta = 1.0 - 2.0 * u.x;
    }
    else
    {
        float s = (1.0 - g * g) / (1.0 - g + 2.0 * g * u.x);
        cos_theta = clamp((1.0 + g * g - s * s) / (2.0 * g), -1.0, 1.0);
    }
    float sin_theta = sqrt(saturate(1.0 - cos_theta * cos_theta));
    float phi = TAU * u.y;
    float3 tangent, bitangent;
    orthonormal_basis(direction, tangent, bitangent);
    return normalize((tangent * cos(phi) + bitangent * sin(phi)) * sin_theta + direction * cos_theta);
}

// A new direction for a path that scattered in a cloud while travelling
// along `direction`, picked with exactly cloud_phase()'s density, so the
// phase function and its density cancel in the path's weight.
float3 sample_cloud_phase(float3 direction, inout Rng rng)
{
    float g = rng_next(rng) < 0.65 ? 0.8 : -0.25;
    return sample_henyey_greenstein(direction, g, rng_next2(rng));
}

// Sunlight (or moonlight) scattered toward the previous point of a path
// that collided with a droplet at `position` while travelling along
// `direction`.
float3 cloud_sun_light(float3 position, float3 direction)
{
    float3 sun = g_frame.sun_direction.xyz;
    float3 sunlight = g_frame.sun_illuminance.rgb * sun_transmittance(atmosphere_radius(position), sun.y);
    return sunlight * exp(-cloud_sun_optical_depth(position)) * cloud_phase(dot(direction, sun));
}

#endif
