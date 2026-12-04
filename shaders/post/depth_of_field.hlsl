// Depth of field: blurs what is nearer or farther than the focus distance
// the way a real lens of a given focal length and aperture would.
//
// The blur at each pixel is its circle of confusion (CoC), from the thin
// lens equation. Each pixel gathers samples from a disc around it; a sample
// counts if its own blur disc reaches this pixel, so out-of-focus
// foreground spills over a sharp background (as it does through a real lens)
// while a sharp foreground never picks up the background's blur. Runs at
// display resolution after upscaling. The Rust side is
// crates/tarn_render/src/lens.rs.
#include "core/frame.hlsl"

cbuffer Pass : register(b2)
{
    uint p_input;  // Texture2D<float4>, display resolution
    uint p_output; // RWTexture2D<float4>, display resolution
    uint p_depth;  // Texture2D<float>, render resolution
    uint p_pad0;
    float p_focus;        // meters; 0 or less focuses on whatever is at the center of the screen
    float p_aperture;     // lens opening diameter in meters (focal length / f-number)
    float p_focal_length; // meters
    float p_max_pixels;   // largest blur radius, in display pixels
};

static const uint SAMPLES = 48;
static const float SENSOR_WIDTH = 0.036; // meters: a full-frame sensor
static const float GOLDEN_ANGLE = 2.39996323;

float distance_at(Texture2D<float> depth_texture, float2 uv)
{
    float depth = depth_texture.SampleLevel(g_point_clamp, uv, 0.0);
    return depth > 0.0 ? linear_depth(depth) : 1e5;
}

// Radius of the circle of confusion in display pixels for something
// `distance` meters away.
float coc_pixels(float distance, float focus)
{
    float f = p_focal_length;
    float coc = p_aperture * f * abs(distance - focus) / (distance * max(focus - f, 1e-3));
    return min(0.5 * coc / SENSOR_WIDTH * g_frame.display_size.x, p_max_pixels);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= uint2(g_frame.display_size.xy)))
        return;
    Texture2D<float4> input = ResourceDescriptorHeap[p_input];
    RWTexture2D<float4> output = ResourceDescriptorHeap[p_output];
    Texture2D<float> depth_texture = ResourceDescriptorHeap[p_depth];

    float focus = p_focus;
    if (focus <= 0.0)
    {
        // Autofocus: the nearest of a few points around the screen's center.
        focus = 1e5;
        for (int y = -1; y <= 1; y++)
            for (int x = -1; x <= 1; x++)
                focus = min(focus, distance_at(depth_texture, 0.5 + float2(x, y) * 0.02));
    }

    float2 uv = (pixel + 0.5) * g_frame.display_size.zw;
    float center_distance = distance_at(depth_texture, uv);
    float center_coc = coc_pixels(center_distance, focus);
    float4 center = input[pixel];
    // Search far enough to catch a blurred foreground spilling over.
    float radius = max(center_coc, min(8.0, p_max_pixels));
    if (radius < 0.75)
    {
        output[pixel] = center;
        return;
    }

    float rotation = frac(52.9829189 * frac(dot(float2(pixel), float2(0.06711056, 0.00583715)))) * TAU;
    float center_weight = 1.0 / max(center_coc * center_coc, 1.0);
    float3 sum = center.rgb * center_weight;
    float total = center_weight;
    for (uint i = 0; i < SAMPLES; i++)
    {
        // A Vogel spiral fills the disc evenly.
        float r = radius * sqrt((i + 0.5) / SAMPLES);
        float angle = i * GOLDEN_ANGLE + rotation;
        float2 offset = float2(cos(angle), sin(angle)) * r;
        float2 at = uv + offset * g_frame.display_size.zw;
        float sample_distance = distance_at(depth_texture, at);
        float sample_coc = coc_pixels(sample_distance, focus);
        // In front of this pixel: counts if its blur reaches here. Behind:
        // limited to this pixel's own blur, so sharp edges stay sharp.
        float reach = sample_distance < center_distance ? sample_coc : min(sample_coc, center_coc);
        float weight = saturate(reach - r + 1.0) / max(sample_coc * sample_coc, 1.0);
        sum += input.SampleLevel(g_linear_clamp, at, 0.0).rgb * weight;
        total += weight;
    }
    output[pixel] = float4(sum / total, center.a);
}
