// Local lights (lamps, lanterns, fires): how much light one sends to a
// point. The list is a StructuredBuffer<LocalLight> in g_frame.light_buffer
// with g_frame.light_count entries; crates/tarn_render/src/local_lights.rs
// fills it from tarn_scene::Light.
//
// Each light is a small glowing ball. Its light falls off with the square of
// the distance (but never more than its radius allows, so it stays finite
// up close), fades smoothly to nothing at its range, and a spotlight's
// beam fades between its inner and outer cone.
#ifndef TARN_LIGHTING_LIGHTS_HLSL
#define TARN_LIGHTING_LIGHTS_HLSL

#include "core/frame.hlsl"
#include "core/brdf.hlsl"

// Mirrors `GpuLight` in crates/tarn_render/src/local_lights.rs.
struct LocalLight
{
    float3 position;
    float radius;
    float3 intensity; // candela, per color channel
    float range;
    float3 direction; // spotlights: where the beam points
    float cos_outer;  // -2 for a light that shines every way
    float cos_inner;
    float3 _pad;
};

uint local_light_count()
{
    return g_frame.light_buffer == INVALID_INDEX ? 0 : g_frame.light_count;
}

LocalLight load_local_light(uint index)
{
    StructuredBuffer<LocalLight> lights = ResourceDescriptorHeap[g_frame.light_buffer];
    return lights[index];
}

// Illuminance (lux) at `position` on a surface facing `light`, coming from
// the point `from` on (or in) it, ignoring anything in between. Also
// returns the unit direction toward `from` and the distance to it.
float3 local_light_illuminance(LocalLight light, float3 position, float3 from, out float3 to_light, out float distance_to)
{
    float3 offset = from - position;
    distance_to = max(length(offset), 1e-4);
    to_light = offset / distance_to;
    float ratio = distance_to / max(light.range, 1e-3);
    float window = pow2(saturate(1.0 - pow2(pow2(ratio))));
    float beam = 1.0;
    if (light.cos_outer > -1.5)
        beam = smoothstep(light.cos_outer, light.cos_inner, dot(-to_light, light.direction));
    return light.intensity * (window * beam / max(pow2(distance_to), pow2(light.radius)));
}

// A random point on the half of a light's ball that faces `position`, for
// soft shadows.
float3 sample_local_light_point(LocalLight light, float3 position, float2 u)
{
    float3 toward = normalize(position - light.position);
    float3 tangent, bitangent;
    orthonormal_basis(toward, tangent, bitangent);
    float3 local = sample_cosine_hemisphere(u);
    return light.position + (tangent * local.x + bitangent * local.y + toward * local.z) * light.radius;
}

// How far a shadow ray from `position` toward a point on the light should
// go: up to the light's ball, so that a mesh drawn as its glowing body (and
// fitting inside the ball) does not block it.
float local_light_shadow_distance(LocalLight light, float3 position)
{
    return max(distance(position, light.position) - light.radius * 1.05, 0.0);
}

#endif
