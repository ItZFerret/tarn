// The split-screen compare view (RenderSettings::compare): over the right
// part of the frame, from `p_split` across, the reference path tracer's
// running average replaces the real-time image, with a thin line between
// them. Runs at display resolution after upscaling and the lens effects; the
// reference average is at render resolution and in nits. The Rust side is
// crates/tarn_render/src/renderer.rs (`add_compare_pass`).
#include "core/frame.hlsl"

cbuffer Pass : register(b2)
{
    uint p_color;     // RWTexture2D<float4>, display resolution, exposed
    uint p_reference; // Texture2D<float4>, render resolution, nits
    float p_split;    // where the reference starts, as a fraction of the width
    float p_pad0;
    float2 p_size;    // display size in pixels
    float2 p_pad1;
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= uint2(p_size)))
        return;
    float split = p_split * p_size.x;
    float x = pixel.x + 0.5;
    if (x < split - 1.0)
        return;
    RWTexture2D<float4> color = ResourceDescriptorHeap[p_color];
    if (x < split + 1.0)
    {
        // White on screen whatever the exposure.
        color[pixel] = float4(1.0, 1.0, 1.0, 1.0);
        return;
    }
    Texture2D<float4> reference = ResourceDescriptorHeap[p_reference];
    float2 uv = (pixel + 0.5) / p_size;
    float3 nits = reference.SampleLevel(g_linear_clamp, uv, 0.0).rgb;
    color[pixel] = float4(nits * g_frame.exposure, 1.0);
}
