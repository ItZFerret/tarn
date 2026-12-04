// Lighting at a point a secondary ray hit: sun, emission and one cheap
// estimate of the light that bounced there before.
#ifndef TARN_LIGHTING_SHADE_HIT_HLSL
#define TARN_LIGHTING_SHADE_HIT_HLSL

#include "core/raytracing.hlsl"
#include "sky/sky.hlsl"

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
    return reflected * sun_illuminance(surface.position);
}

// A cheap stand-in for the light arriving at a surface from everywhere but
// the sun: the sky in the direction the surface mostly faces.
float3 ambient_light(float3 normal)
{
    return sky_radiance(normalize(normal + float3(0.0, 1.0, 0.0))) * 0.5;
}

#endif
