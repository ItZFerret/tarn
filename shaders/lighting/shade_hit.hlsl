// Lighting at a point a secondary ray hit: sun, local lights, emission and
// one cheap estimate of the light that bounced there before.
#ifndef TARN_LIGHTING_SHADE_HIT_HLSL
#define TARN_LIGHTING_SHADE_HIT_HLSL

#include "core/raytracing.hlsl"
#include "sky/sky.hlsl"
#include "water/underwater.hlsl"
#include "lighting/lights.hlsl"

// A direction toward a random point on the sun's disc.
float3 sample_sun_direction(float2 u)
{
    float3 tangent, bitangent;
    float3 sun = g_frame.sun_direction.xyz;
    orthonormal_basis(sun, tangent, bitangent);
    float3 local = sample_cone(u, g_frame.sun_direction.w);
    return normalize(tangent * local.x + bitangent * local.y + sun * local.z);
}

// Sunlight reflected toward `view` (the direction back along the ray).
float3 shade_sun(Surface surface, float3 view, inout Rng rng)
{
    float3 to_sun = sample_sun_direction(rng_next2(rng));
    if (dot(surface.geometric_normal, to_sun) <= 0.0)
        return 0.0;
    BrdfEval brdf = evaluate_brdf(surface, view, to_sun);
    float3 reflected = brdf.diffuse + brdf.specular;
    if (max3(reflected) <= 0.0)
        return 0.0;
    float3 origin = offset_ray_origin(surface.position, surface.geometric_normal);
    if (!trace_visibility(origin, to_sun, 0.0, 1.0e6))
        return 0.0;
    return reflected * sun_illuminance(surface.position) * underwater_sunlight(surface.position);
}

// Light from one local light, picked at random, reflected toward `view`,
// and weighted so that on average it is the light from all of them.
float3 shade_local_lights(Surface surface, float3 view, inout Rng rng)
{
    uint count = local_light_count();
    if (count == 0)
        return 0.0;
    uint index = min(uint(rng_next(rng) * count), count - 1);
    LocalLight light = load_local_light(index);
    float3 from = sample_local_light_point(light, surface.position, rng_next2(rng));
    float3 to_light;
    float distance_to;
    float3 illuminance = local_light_illuminance(light, surface.position, from, to_light, distance_to);
    if (max3(illuminance) <= 0.0 || dot(surface.geometric_normal, to_light) <= 0.0)
        return 0.0;
    BrdfEval brdf = evaluate_brdf(surface, view, to_light);
    float3 reflected = (brdf.diffuse + brdf.specular) * illuminance;
    if (max3(reflected) <= 0.0)
        return 0.0;
    float3 origin = offset_ray_origin(surface.position, surface.geometric_normal);
    if (!trace_visibility(origin, to_light, 0.0, local_light_shadow_distance(light, origin)))
        return 0.0;
    return reflected * count;
}

// Light reflected toward `view` straight from the sun (or moon) and the
// local lights.
float3 shade_direct(Surface surface, float3 view, inout Rng rng)
{
    return shade_sun(surface, view, rng) + shade_local_lights(surface, view, rng);
}

// A cheap stand-in for the light arriving at a surface from everywhere but
// the sun: the sky in the direction the surface mostly faces.
float3 ambient_light(float3 normal)
{
    return sky_radiance(normalize(normal + float3(0.0, 1.0, 0.0))) * 0.5;
}

#endif
