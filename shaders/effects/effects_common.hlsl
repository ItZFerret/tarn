// What the waterfall, lava and particle shaders share: their pass constants
// and a few helpers. See crates/tarn_render/src/effects.rs.
#ifndef TARN_EFFECTS_COMMON_HLSL
#define TARN_EFFECTS_COMMON_HLSL

#include "core/frame.hlsl"
#include "core/raytracing.hlsl"
#include "sky/sky.hlsl"

// Mirrors `Pass` in crates/tarn_render/src/effects.rs.
struct EffectsPass
{
    uint opaque_color;  // Texture2D<float4>: the lit scene before any water, exposed
    uint opaque_depth;  // Texture2D<float>: its depth buffer
    uint emitters;      // StructuredBuffer<GpuEmitter>, or INVALID_INDEX
    uint emitter_count;
    float4 glow;        // rgb = illuminance (lux) the lava throws onto smoke just above it,
                        // w = how strong the current lava burst is (0..1)
};

cbuffer Pass : register(b2)
{
    EffectsPass p_effects;
};

struct EffectsOut
{
    float4 color : SV_Target0;
    float4 motion : SV_Target1;
};

// Screen motion from this frame's clip position back to the previous
// frame's, as the motion target stores it.
float4 effects_motion(float4 clip, float4 prev_clip)
{
    float2 uv = ndc_to_uv(clip.xy / clip.w);
    float2 prev_uv = ndc_to_uv(prev_clip.xy / prev_clip.w);
    return float4(prev_uv - uv, prev_clip.w - clip.w, 0.0);
}

// A repeatable value in [0, 1) for two integers. The same hash as `hash01`
// in crates/tarn_scene/src/effects.rs: the lava bursts drawn here and the
// lights the application flares with them must agree.
float effects_hash01(uint a, uint b)
{
    uint h = (a * 0x9e3779b1u) ^ (b * 0x85ebca77u);
    h ^= h >> 15;
    h *= 0x2c1b3c6du;
    h ^= h >> 12;
    h *= 0x297a2d39u;
    h ^= h >> 15;
    return (h >> 8) * (1.0 / 16777216.0);
}

// Seconds between the starts of lava bursts. Mirrors `LAVA_BURST_PERIOD`.
static const float LAVA_BURST_PERIOD = 6.5;

// Which lava burst is under way at `time` (x, as an integer) and how many
// seconds ago it started (y). Mirrors `burst_clock` in
// crates/tarn_scene/src/effects.rs.
float2 lava_burst_clock(uint seed, float time)
{
    float slot = floor(time / LAVA_BURST_PERIOD);
    uint index = uint(max(slot, 0.0));
    float start = (slot + 0.6 * effects_hash01(seed, index)) * LAVA_BURST_PERIOD;
    if (time >= start)
        return float2(index, time - start);
    uint previous = index > 0 ? index - 1 : 0;
    start = (slot - 1.0 + 0.6 * effects_hash01(seed, previous)) * LAVA_BURST_PERIOD;
    return float2(previous, time - start);
}

// How large burst `index` is, 0.3 (a splutter) to 1 (a fountain). Mirrors
// `burst_size`.
float lava_burst_size(uint seed, uint index)
{
    float roll = effects_hash01(seed ^ 0x5bd1e995u, index);
    return 0.3 + 0.7 * roll * roll;
}

// Fraction of sunlight reaching `position` past the terrain and everything
// else in the ray tracing scene, ignoring the first `skip` meters. For pixel
// shaders only: ray queries are kept out of vertex shaders (a first version
// of particles.hlsl traced from its vertex shader and the GPU faulted).
float effects_sun_visibility(float3 position, float skip)
{
    float3 sun = g_frame.sun_direction.xyz;
    if (sun.y <= -0.05)
        return 0.0;
    // A ray from a non-finite origin is undefined behavior in DXR.
    if (any(!isfinite(position)) || !isfinite(skip))
        return 1.0;
    return trace_visibility(position, sun, skip, 1.0e6) ? 1.0 : 0.0;
}

// `v` scaled to unit length, or `fallback` if it is too short (or not
// finite) to have a direction.
float3 safe_normalize(float3 v, float3 fallback)
{
    float length_squared = dot(v, v);
    return (length_squared > 1e-12 && isfinite(length_squared)) ? v * rsqrt(length_squared) : fallback;
}

// Color of glowing rock at relative temperature `t` (0 = just glowing,
// 1 = freshly exposed melt), scaled to luminance 1: deep red through
// orange to yellow, roughly as a black body from 900 to 1450 K looks.
float3 lava_color(float t)
{
    float3 red = float3(1.0, 0.10, 0.015);
    float3 orange = float3(1.0, 0.38, 0.07);
    float3 yellow = float3(1.0, 0.72, 0.35);
    float3 color = t < 0.5 ? lerp(red, orange, t * 2.0) : lerp(orange, yellow, t * 2.0 - 1.0);
    return color / luminance(color);
}

#endif
