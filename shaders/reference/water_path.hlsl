// Water for rays: the reference renderer's paths, and the real-time
// integrators' traced rays (water_seen_by_ray, used by lighting/trace.hlsl).
//
// Water is not in the acceleration structure (the real-time path draws it
// in its own pass), so rays find it on their own: the sea is the
// plane at sea level, and rivers and lakes are the landscape's water-level
// texture, which a ray is marched against. At the surface a path is
// reflected or refracted as by a smooth dielectric (exact Fresnel, choosing
// one or the other at random in proportion), and while it travels through
// water it is dimmed and picks up the light the water scatters
// (water/water_glow.hlsl, the same estimate the real-time view from under
// water uses).
//
// The sea's surface is tilted by the simulated waves (their slopes, read at
// a footprint that matches the path's), but stays at sea level rather than
// moving up and down with them. Rivers and lakes are flat.
#ifndef TARN_REFERENCE_WATER_PATH_HLSL
#define TARN_REFERENCE_WATER_PATH_HLSL

#include "water/water_glow.hlsl"
#include "water/ocean_common.hlsl"

struct WaterHit
{
    bool found;
    float t;
    bool fresh; // a river or lake rather than the sea
};

// Elevation of the rivers and lakes over `xz`, or NO_WATER_LEVEL.
float inland_level(float2 xz)
{
    if (g_frame.inland_water_level == INVALID_INDEX || g_frame.terrain_extent.w <= 0.0 ||
        max(abs(xz.x), abs(xz.y)) >= g_frame.terrain_extent.x)
        return NO_WATER_LEVEL;
    Texture2D<float> levels = ResourceDescriptorHeap[g_frame.inland_water_level];
    return levels.SampleLevel(g_linear_clamp, xz * g_frame.terrain_extent.y + 0.5, 0.0);
}

// Height of a point above the river or lake surface under it (very large
// where there is none).
float above_inland(float3 p)
{
    return p.y - inland_level(p.xz);
}

// The first water surface along a ray, before `t_end`. Rivers and lakes
// are looked for up to `inland_span` meters away, in `steps` steps.
WaterHit find_water_within(float3 origin, float3 direction, float t_end, uint steps, float inland_span)
{
    WaterHit result;
    result.found = false;
    result.t = t_end;
    result.fresh = false;

    // The sea.
    if (g_frame.ocean.y > 0.5 && abs(direction.y) > 1e-6)
    {
        float t = (g_frame.ocean.x - origin.y) / direction.y;
        if (t > 0.0 && t < result.t)
        {
            result.found = true;
            result.t = t;
        }
    }

    // Rivers and lakes: step along the ray (more finely near its start)
    // until it changes sides of the surface, then halve the interval.
    if (g_frame.inland_water_level != INVALID_INDEX)
    {
        float span = min(result.t, inland_span);
        bool start_above = above_inland(origin) > 0.0;
        float near = 0.0;
        for (uint i = 1; i <= steps; i++)
        {
            float far = span * pow2(float(i) / steps);
            if ((above_inland(origin + direction * far) > 0.0) != start_above)
            {
                for (uint j = 0; j < 12; j++)
                {
                    float middle = 0.5 * (near + far);
                    if ((above_inland(origin + direction * middle) > 0.0) == start_above)
                        near = middle;
                    else
                        far = middle;
                }
                result.found = true;
                result.t = far;
                result.fresh = true;
                break;
            }
            near = far;
        }
    }
    return result;
}

// The first water surface along a reference path, before `t_end`.
WaterHit find_water(float3 origin, float3 direction, float t_end)
{
    return find_water_within(origin, direction, t_end, 64, 4000.0);
}

// The water's elevation where a path in it is, for its glow.
float surface_level(float2 xz, bool fresh)
{
    return fresh ? inland_level(xz) : g_frame.ocean.x;
}

// Fresnel reflectance of a smooth boundary for light arriving at `cos_i`
// to the normal, where `eta` is the far side's index of refraction over the
// near side's. One under total internal reflection.
float fresnel_dielectric(float cos_i, float eta)
{
    float sin2_t = (1.0 - cos_i * cos_i) / (eta * eta);
    if (sin2_t >= 1.0)
        return 1.0;
    float cos_t = sqrt(1.0 - sin2_t);
    float rs = (cos_i - eta * cos_t) / (cos_i + eta * cos_t);
    float rp = (eta * cos_i - cos_t) / (eta * cos_i + cos_t);
    return 0.5 * (rs * rs + rp * rp);
}

// The upward normal of the water at `position`, for a path whose footprint
// there is `footprint` meters wide.
float3 water_normal(float3 position, bool fresh, float footprint)
{
    int constants = int(g_frame.ocean.z);
    if (fresh || constants < 0)
        return float3(0.0, 1.0, 0.0);
    StructuredBuffer<OceanConstants> buffer = ResourceDescriptorHeap[constants];
    OceanSurface surface = sample_ocean_surface(buffer[0], position.xz, float2(footprint, 0.0), float2(0.0, footprint));
    return normalize(float3(-surface.slope.x, 1.0, -surface.slope.y));
}

// The light a real-time traced ray sees where it meets water at `position`
// from above, arriving along `direction`, `distance` meters from where it
// started: the sky reflected by the surface (exact Fresnel), and the light
// the water scatters up out of its depths. The bottom is not traced; deep
// water is assumed. (The reference renderer instead carries on through.)
float3 water_seen_by_ray(float3 position, float3 direction, float distance, bool fresh)
{
    float3 normal = water_normal(position, fresh, max(distance * 0.01, 0.05));
    float cos_i = saturate(dot(-direction, normal));
    float reflectance = fresnel_dielectric(max(cos_i, 1e-3), WATER_IOR);
    float3 reflected = reflect(direction, normal);
    reflected.y = abs(reflected.y);
    float3 refracted = refract(direction, normal, 1.0 / WATER_IOR);
    float3 below = any(refracted != 0.0) ? water_glow(2.0, refracted, fresh) : 0.0;
    return reflectance * sky_radiance(reflected) + (1.0 - reflectance) * below;
}

// Whether `position` is above both the sea and any river or lake under it:
// where real-time rays look for water at all.
bool above_water(float3 position)
{
    bool above_sea = g_frame.ocean.y <= 0.5 || position.y > g_frame.ocean.x;
    return above_sea && above_inland(position) > 0.0;
}

// Dims a path that crossed `distance` meters of water along `direction`
// starting at `origin`, and adds the light the water scattered into it.
void travel_through_water(float3 origin, float3 direction, float distance, bool fresh, inout float3 radiance, inout float3 throughput)
{
    float3 transmittance = exp(-water_extinction(fresh) * distance);
    // The light in the water is taken at a point a little way along.
    float3 sample_point = origin + direction * min(distance, 8.0) * 0.5;
    float depth = max(surface_level(sample_point.xz, fresh) - sample_point.y, 0.0);
    radiance += throughput * water_glow(depth, direction, fresh) * (1.0 - transmittance);
    throughput *= transmittance;
}

// Reflects or refracts a path that reached the water's surface at
// `position`, choosing at random in proportion to the Fresnel reflectance.
// Updates whether the path is now in the water, and returns the new
// direction; `origin` becomes the point to continue from.
float3 cross_water_surface(float3 position, float3 direction, float footprint, bool fresh, inout bool in_water, out float3 origin, inout Rng rng)
{
    float3 up = float3(0.0, 1.0, 0.0);
    float3 normal = water_normal(position, fresh, footprint);
    // The side of the surface the path arrives from.
    float3 facing = in_water ? -normal : normal;
    float cos_i = dot(-direction, facing);
    if (cos_i <= 0.0)
    {
        // A wave's slope faces away from the path: use the flat surface.
        facing = in_water ? -up : up;
        cos_i = abs(direction.y);
    }
    float eta = in_water ? 1.0 / WATER_IOR : WATER_IOR;
    float3 next;
    if (rng_next(rng) < fresnel_dielectric(cos_i, eta))
    {
        next = reflect(direction, facing);
        // Stay on this side of the (flat) surface the path is tracked
        // against.
        next.y = in_water ? -abs(next.y) : abs(next.y);
    }
    else
    {
        next = refract(direction, facing, 1.0 / eta);
        next.y = in_water ? abs(next.y) : -abs(next.y);
        in_water = !in_water;
    }
    next = normalize(next);
    origin = position + up * (in_water ? -1e-3 : 1e-3) * max(1.0, abs(position.y));
    return next;
}

#endif
