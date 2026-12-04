// Motion blur: smears each pixel along the way it moved on screen during the
// time the virtual shutter was open.
//
// Runs at display resolution after upscaling. The motion vectors (render
// resolution) hold, per pixel, where it was on screen last frame; the blur
// covers `p_shutter` of that path, centered on now. To keep a moving object
// from smearing the background into itself (and a still background from
// smearing into a moving object), a sample counts only if it is the
// background behind this pixel or a foreground object whose own blur reaches
// this far. The Rust side is crates/tarn_render/src/lens.rs.
#include "core/frame.hlsl"

cbuffer Pass : register(b2)
{
    uint p_input;  // Texture2D<float4>, display resolution
    uint p_output; // RWTexture2D<float4>, display resolution
    uint p_depth;  // Texture2D<float>, render resolution
    uint p_motion; // Texture2D<float4>, render resolution, xy = previous uv - current uv
    float p_shutter;     // fraction of the frame time the shutter is open
    float p_max_pixels;  // longest blur, in display pixels
    float2 p_pad;
};

static const uint MAX_SAMPLES = 16;

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= uint2(g_frame.display_size.xy)))
        return;
    Texture2D<float4> input = ResourceDescriptorHeap[p_input];
    RWTexture2D<float4> output = ResourceDescriptorHeap[p_output];
    Texture2D<float> depth_texture = ResourceDescriptorHeap[p_depth];
    Texture2D<float4> motion_texture = ResourceDescriptorHeap[p_motion];

    float2 uv = (pixel + 0.5) * g_frame.display_size.zw;
    float4 center = input[pixel];
    // The blur, in uv, and its length in display pixels.
    float2 blur = -motion_texture.SampleLevel(g_point_clamp, uv, 0.0).xy * p_shutter;
    float2 blur_pixels = blur * g_frame.display_size.xy;
    float length_pixels = length(blur_pixels);
    if (length_pixels < 0.5)
    {
        output[pixel] = center;
        return;
    }
    if (length_pixels > p_max_pixels)
    {
        blur *= p_max_pixels / length_pixels;
        length_pixels = p_max_pixels;
    }
    float center_depth = linear_depth(depth_texture.SampleLevel(g_point_clamp, uv, 0.0));

    uint samples = clamp(uint(ceil(length_pixels * 0.5)), 4u, MAX_SAMPLES);
    // Interleaved gradient noise breaks the samples' banding into fine grain.
    float jitter = frac(52.9829189 * frac(dot(float2(pixel) + 5.588238 * float(g_frame.frame_index & 63u), float2(0.06711056, 0.00583715))));
    float3 sum = center.rgb;
    float total = 1.0;
    for (uint i = 0; i < samples; i++)
    {
        float t = (i + jitter) / samples - 0.5;
        float2 at = uv + blur * t;
        float distance_pixels = abs(t) * length_pixels;
        float sample_depth = linear_depth(depth_texture.SampleLevel(g_point_clamp, at, 0.0));
        float sample_length = length(motion_texture.SampleLevel(g_point_clamp, at, 0.0).xy * p_shutter * g_frame.display_size.xy);
        // Behind this pixel: smeared by this pixel's own motion. In front:
        // only if that object's motion reaches here.
        float behind = saturate((sample_depth - center_depth) / (0.02 * center_depth) + 0.5);
        float reach = lerp(sample_length, length_pixels, behind);
        float weight = saturate(reach - distance_pixels + 1.0);
        sum += input.SampleLevel(g_linear_clamp, at, 0.0).rgb * weight;
        total += weight;
    }
    output[pixel] = float4(sum / total, center.a);
}
