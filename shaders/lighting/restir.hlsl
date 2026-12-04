// Direct light from the local lights, by ReSTIR (reservoir-based
// spatiotemporal importance resampling; Bitterli et al., "Spatiotemporal
// reservoir resampling for real-time ray tracing with dynamic direct
// lighting", 2020).
//
// Tracing a shadow ray to every light is too slow when there are many, and
// one random light per pixel is noisy. Instead each pixel keeps a
// "reservoir": one light chosen from many candidates, in proportion to how
// much it would light the pixel, with a weight that keeps the estimate
// unbiased. Every frame:
//
//   1. (this file, default) Pick a few random lights and keep one of them in
//      a fresh reservoir; merge in last frame's reservoir from where this
//      surface was then (temporal reuse), so good picks carry over.
//   2. (RESTIR_SPATIAL) Merge in the reservoirs of a few nearby pixels on
//      similar surfaces (spatial reuse), then trace one shadow ray to the
//      light that won and write its light.
//
// The candidates' weights ignore shadows (that would need a ray each); only
// the final pick is tested. That makes the result slightly biased where
// lights are partly hidden, which is the usual trade.
//
// Reservoir textures (Rgba32Float): x = light index (as bits), y = W (the
// pick's unbiased contribution weight), z = M (how many candidates it
// stands for), w = view depth (to check reuse against).
// Rust side: crates/tarn_render/src/local_lights.rs.
#include "geometry/gbuffer_output.hlsl"
#include "lighting/lights.hlsl"
#include "core/raytracing.hlsl"

cbuffer Pass : register(b2)
{
    GBufferIndices p_gbuffer;
    uint p_previous;  // Texture2D<float4>: last frame's reservoirs (pass 1), this frame's (pass 2)
    uint p_output;    // RWTexture2D<float4>: reservoirs (pass 1), exposed radiance (pass 2)
    uint p_has_history;
    uint p_candidates; // random lights tried per pixel
};

static const uint NO_LIGHT = 0xffffffff;
// Last frame's reservoir may stand for at most this many times the
// candidates of a fresh one, so that the result keeps up with change.
static const float HISTORY_LIMIT = 20.0;

struct Reservoir
{
    uint light;
    float weight_sum;
    float m;
    float target; // target value of the kept light
};

Reservoir empty_reservoir()
{
    Reservoir r;
    r.light = NO_LIGHT;
    r.weight_sum = 0.0;
    r.m = 0.0;
    r.target = 0.0;
    return r;
}

// Offers `light` (with target value `target`) to the reservoir with
// resampling weight `weight`, standing for `m` candidates.
void offer(inout Reservoir r, uint light, float weight, float target, float m, float u)
{
    r.weight_sum += weight;
    r.m += m;
    if (weight > 0.0 && u * r.weight_sum <= weight)
    {
        r.light = light;
        r.target = target;
    }
}

// The unbiased contribution weight W of the kept light.
float contribution_weight(Reservoir r)
{
    return r.target > 0.0 ? r.weight_sum / (r.m * r.target) : 0.0;
}

// What the pixel would receive from `index` if nothing were in the way:
// reflected light from the light's center, and its brightness (the target
// function the resampling aims for).
float3 unshadowed(Surface surface, float3 view, uint index, out float target)
{
    LocalLight light = load_local_light(index);
    float3 to_light;
    float distance_to;
    float3 illuminance = local_light_illuminance(light, surface.position, light.position, to_light, distance_to);
    target = 0.0;
    if (dot(surface.normal, to_light) <= 0.0 || max3(illuminance) <= 0.0)
        return 0.0;
    BrdfEval brdf = evaluate_brdf(surface, view, to_light);
    float3 reflected = (brdf.diffuse + brdf.specular) * illuminance;
    target = luminance(reflected);
    return reflected;
}

float target_of(Surface surface, float3 view, uint index)
{
    float target;
    unshadowed(surface, view, index, target);
    return target;
}

float4 pack(Reservoir r, float depth)
{
    return float4(asfloat(r.light), contribution_weight(r), r.m, depth);
}

// A stored reservoir, re-evaluated for `surface` (whose target values
// differ from those of the pixel it came from).
Reservoir unpack(float4 stored, Surface surface, float3 view, out float weight)
{
    Reservoir r = empty_reservoir();
    weight = 0.0;
    r.light = asuint(stored.x);
    r.m = stored.z;
    if (r.light == NO_LIGHT || r.light >= local_light_count() || stored.y <= 0.0)
    {
        r.light = NO_LIGHT;
        return r;
    }
    r.target = target_of(surface, view, r.light);
    weight = r.target * stored.y * r.m;
    return r;
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= uint2(g_frame.render_size.xy)))
        return;
    RWTexture2D<float4> output = ResourceDescriptorHeap[p_output];
    Texture2D<float4> previous = ResourceDescriptorHeap[p_previous];
    Surface surface;
    float depth;
    if (!load_gbuffer(p_gbuffer, pixel, surface, depth))
    {
        output[pixel] = float4(asfloat(NO_LIGHT), 0.0, 0.0, 0.0);
        return;
    }
    float view_depth = linear_depth(depth);
    float3 view = normalize(g_frame.camera_position.xyz - surface.position);
    uint count = local_light_count();

#ifndef RESTIR_SPATIAL
    Rng rng = rng_init(pixel, g_frame.frame_index * 2u);
    // 1. Candidates, picked uniformly.
    Reservoir r = empty_reservoir();
    uint candidates = min(p_candidates, count);
    for (uint i = 0; i < candidates; i++)
    {
        uint index = min(uint(rng_next(rng) * count), count - 1);
        float target = target_of(surface, view, index);
        offer(r, index, target * count, target, 1.0, rng_next(rng));
    }

    // Temporal reuse: the reservoir from where this surface was last frame.
    if (p_has_history != 0)
    {
        Texture2D<float4> motion = ResourceDescriptorHeap[p_gbuffer.motion];
        float2 uv = (pixel + 0.5) * g_frame.render_size.zw;
        float2 prev_uv = uv + motion[pixel].xy;
        if (all(prev_uv > 0.0) && all(prev_uv < 1.0))
        {
            float4 stored = previous[uint2(prev_uv * g_frame.render_size.xy)];
            if (abs(stored.w - view_depth) < 0.1 * view_depth)
            {
                stored.z = min(stored.z, HISTORY_LIMIT * max(float(candidates), 1.0));
                float weight;
                Reservoir old = unpack(stored, surface, view, weight);
                offer(r, old.light, weight, old.target, old.m, rng_next(rng));
            }
        }
    }
    output[pixel] = pack(r, view_depth);
#else
    Rng rng = rng_init(pixel, g_frame.frame_index * 2u + 1u);
    // 2. Spatial reuse from a few nearby pixels on similar surfaces.
    float weight;
    Reservoir r = unpack(previous[pixel], surface, view, weight);
    Reservoir merged = empty_reservoir();
    offer(merged, r.light, weight, r.target, r.m, rng_next(rng));
    static const uint NEIGHBORS = 4;
    static const float RADIUS = 16.0;
    for (uint i = 0; i < NEIGHBORS; i++)
    {
        float2 offset = (rng_next2(rng) * 2.0 - 1.0) * RADIUS;
        int2 other = int2(pixel) + int2(offset);
        if (any(other < 0) || any(other >= int2(g_frame.render_size.xy)))
            continue;
        float4 stored = previous[uint2(other)];
        if (abs(stored.w - view_depth) > 0.1 * view_depth)
            continue;
        float neighbor_weight;
        Reservoir neighbor = unpack(stored, surface, view, neighbor_weight);
        offer(merged, neighbor.light, neighbor_weight, neighbor.target, neighbor.m, rng_next(rng));
    }

    // Shade with the winner: one shadow ray to a random point on it.
    float3 radiance = 0.0;
    float w = contribution_weight(merged);
    if (merged.light != NO_LIGHT && w > 0.0)
    {
        LocalLight light = load_local_light(merged.light);
        float3 from = sample_local_light_point(light, surface.position, rng_next2(rng));
        float3 to_light;
        float distance_to;
        float3 illuminance = local_light_illuminance(light, surface.position, from, to_light, distance_to);
        if (dot(surface.normal, to_light) > 0.0)
        {
            float3 origin = offset_ray_origin(surface.position, surface.normal);
            if (trace_visibility(origin, to_light, 0.0, local_light_shadow_distance(light, origin)))
            {
                BrdfEval brdf = evaluate_brdf(surface, view, to_light);
                radiance = (brdf.diffuse + brdf.specular) * illuminance * w;
            }
        }
    }
    output[pixel] = float4(expose(radiance), 1.0);
#endif
}
