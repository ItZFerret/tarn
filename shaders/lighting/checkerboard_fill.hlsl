// Fills in the pixels the trace pass skipped under checkerboard tracing
// (RenderSettings::checkerboard). The trace pass traces only every other
// pixel, alternating the pattern each frame; each skipped pixel here takes
// the average of its four traced neighbors, weighted toward the ones on the
// same surface (similar depth and facing). The denoiser's history then
// blends the two halves over frames. Works in place: it writes only skipped
// pixels and reads only traced ones. The Rust side is
// crates/tarn_render/src/lighting.rs (`checkerboard_fill_pass`).
#include "geometry/gbuffer_output.hlsl"

cbuffer Pass : register(b2)
{
    GBufferIndices p_gbuffer;
    uint p_visibility; // RWTexture2D<float>
    uint p_diffuse;    // RWTexture2D<float4>, rgb exposed radiance, a = hit distance
    uint p_specular;   // RWTexture2D<float4>, rgb exposed radiance, a = hit distance
    uint p_pad0;
};

// Whether the trace pass skipped `pixel` this frame (it must agree with
// lighting/trace.hlsl).
bool skipped(uint2 pixel)
{
    return ((pixel.x + pixel.y + g_frame.frame_index) & 1) != 0;
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    uint2 size = uint2(g_frame.render_size.xy);
    if (any(pixel >= size) || !skipped(pixel))
        return;
    Surface surface;
    float depth;
    if (!load_gbuffer(p_gbuffer, pixel, surface, depth))
        return; // sky: the trace pass wrote it
    float view_depth = linear_depth(depth);

    RWTexture2D<float> visibility = ResourceDescriptorHeap[p_visibility];
    RWTexture2D<float4> diffuse = ResourceDescriptorHeap[p_diffuse];
    RWTexture2D<float4> specular = ResourceDescriptorHeap[p_specular];
    const int2 offsets[4] = { int2(-1, 0), int2(1, 0), int2(0, -1), int2(0, 1) };
    float weights = 0.0;
    float sum_visibility = 0.0;
    float4 sum_diffuse = 0.0;
    float4 sum_specular = 0.0;
    for (uint i = 0; i < 4; i++)
    {
        int2 neighbor = int2(pixel) + offsets[i];
        if (any(neighbor < 0) || any(neighbor >= int2(size)))
            continue;
        Surface other;
        float other_depth;
        if (!load_gbuffer(p_gbuffer, uint2(neighbor), other, other_depth))
            continue;
        float depth_change = abs(linear_depth(other_depth) - view_depth) / max(view_depth, 1e-3);
        float weight = exp(-depth_change * 20.0) * pow(saturate(dot(other.normal, surface.normal)), 8.0) + 1e-4;
        sum_visibility += visibility[neighbor] * weight;
        sum_diffuse += diffuse[neighbor] * weight;
        sum_specular += specular[neighbor] * weight;
        weights += weight;
    }
    if (weights <= 0.0)
    {
        // No traced neighbor on screen: unlit is safer than garbage.
        visibility[pixel] = 1.0;
        diffuse[pixel] = 0.0;
        specular[pixel] = 0.0;
        return;
    }
    visibility[pixel] = sum_visibility / weights;
    diffuse[pixel] = sum_diffuse / weights;
    specular[pixel] = sum_specular / weights;
}
