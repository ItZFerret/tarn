// Draws rivers and lakes.
//
// Their surface is a mesh built from the landscape's hydrology: one vertex
// per height sample that has water, at the water's elevation, carrying the
// velocity of the current there. The look is the same water shading the sea
// uses. What differs is the ripples: instead of ocean waves, the surface
// carries the sea simulation's small waves along with the current.
//
// Root constants: g_root0 = bindless index of the vertex buffer.
#include "water/ocean_common.hlsl"
#include "water/water_shading.hlsl"

cbuffer Pass : register(b2)
{
    OceanConstants p_ocean;
    WaterScreen p_screen;
};

// Mirrors `WaterVertex` in crates/tarn_render/src/landscape.rs.
struct WaterVertex
{
    float3 position;
    float depth; // meters of water above the bed
    float2 flow; // surface velocity in m/s, world xz
    float2 _pad;
};

struct VsOut
{
    float4 position : SV_Position;
    float3 world : WORLD;
    float2 flow : FLOW;
    float depth : DEPTH;
    float4 clip : CLIP;
    float4 prev_clip : PREVCLIP;
};

struct PsOut
{
    float4 color : SV_Target0;
    float4 motion : SV_Target1;
};

VsOut vs_main(uint vertex_id : SV_VertexID)
{
    StructuredBuffer<WaterVertex> vertices = ResourceDescriptorHeap[g_root0];
    WaterVertex vertex = vertices[vertex_id];

    VsOut output;
    output.world = vertex.position;
    output.flow = vertex.flow;
    output.depth = vertex.depth;
    output.position = mul(g_frame.view_proj, float4(vertex.position, 1.0));
    output.clip = mul(g_frame.view_proj_no_jitter, float4(vertex.position, 1.0));
    output.prev_clip = mul(g_frame.prev_view_proj_no_jitter, float4(vertex.position, 1.0));
    return output;
}

// Slope of the small waves at `xz`, and the slope variance of those too
// small for the pixel to show. Only the finer cascades are used: a river has
// no room for swell.
float3 ripples(float2 xz, float2 dx, float2 dy)
{
    float2 slope = 0.0;
    float variance = p_ocean.ripple_variance;
    float footprint = sqrt(max(length(dx), length(dy)) * max(min(length(dx), length(dy)), 1e-4));
    for (uint i = 1; i < OCEAN_CASCADES; i++)
    {
        OceanCascade cascade = p_ocean.cascades[i];
        float lod = log2(max(footprint / cascade.texel, 1.0));
        float weight = ocean_cascade_weight(cascade, lod);
        variance += cascade.slope_variance * lerp(1.0, ocean_filtered_fraction(cascade, footprint), weight);
        if (weight <= 0.0)
            continue;
        Texture2D<float4> derivatives = ResourceDescriptorHeap[cascade.derivatives];
        slope += derivatives.SampleGrad(g_aniso_wrap, xz / cascade.length, dx / cascade.length, dy / cascade.length).xy * weight;
    }
    return float3(slope, variance);
}

PsOut ps_main(VsOut input)
{
    float2 xz = input.world.xz;
    float2 dx = ddx(xz);
    float2 dy = ddy(xz);
    float speed = length(input.flow);

    // Carry the ripples downstream. A pattern dragged along by a current
    // that differs from place to place stretches without limit, so two
    // copies run half a cycle apart and each fades out before it restarts.
    static const float CYCLE = 4.0; // seconds
    float3 carried = 0.0;
    for (uint copy = 0; copy < 2; copy++)
    {
        float phase = frac(g_frame.time / CYCLE + 0.5 * copy);
        float weight = 1.0 - abs(2.0 * phase - 1.0);
        float2 moved = xz - input.flow * ((phase - 0.5) * CYCLE) + 31.7 * copy;
        carried += ripples(moved, dx, dy) * weight;
    }
    // Still water is nearly flat; the faster the current, the rougher. The
    // shallows at the banks are calmer than mid-stream.
    float strength = (0.22 + 0.5 * saturate(speed / 2.5)) * smoothstep(0.0, 0.5, input.depth + 0.15);
    float2 slope = carried.xy * strength;

    WaterPoint water;
    water.position = input.world;
    water.normal = normalize(float3(-slope.x, 1.0, -slope.y));
    // White water where the current is fast.
    water.foam = saturate((speed - 2.3) * 0.7) * 0.6;
    water.variance = carried.z * strength * strength;
    water.height = 0.0;
    water.view_depth = input.clip.w;
    water.rest = xz;
    water.surf = 0.0;

    PsOut output;
    output.color = float4(expose(shade_water(water, p_screen, input.position.xy)), 1.0);
    float2 uv = ndc_to_uv(input.clip.xy / input.clip.w);
    float2 prev_uv = ndc_to_uv(input.prev_clip.xy / input.prev_clip.w);
    output.motion = float4(prev_uv - uv, input.prev_clip.w - input.clip.w, 0.0);
    return output;
}
