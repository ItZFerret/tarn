// Smooths the noisy cloud march over time. Each pixel looks up where the
// cloud it sees was on screen last frame and blends most of that history
// with a little of the new sample. History that disagrees with everything
// around the new sample (because the view changed) is pulled back into range.
#include "core/frame.hlsl"

cbuffer Pass : register(b2)
{
    uint p_color;     // Texture2D<float4>, this frame's march
    uint p_distance;  // Texture2D<float>, kilometers
    uint p_history;   // Texture2D<float4>, last frame's output
    uint p_out_color; // RWTexture2D<float4>
    float2 p_size;
    float2 p_inv_size;
    uint p_has_history;
    uint p_pad0;
    uint p_pad1;
    uint p_pad2;
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    int2 pixel = id.xy;
    if (any(pixel >= int2(p_size)))
        return;
    Texture2D<float4> color_texture = ResourceDescriptorHeap[p_color];
    Texture2D<float> distance_texture = ResourceDescriptorHeap[p_distance];
    RWTexture2D<float4> out_color = ResourceDescriptorHeap[p_out_color];

    float4 current = color_texture[pixel];
    if (p_has_history == 0)
    {
        out_color[pixel] = current;
        return;
    }

    // Statistics of the 3x3 neighborhood.
    float4 mean = 0.0;
    float4 squares = 0.0;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            float4 tap = color_texture[clamp(pixel + int2(x, y), 0, int2(p_size) - 1)];
            mean += tap;
            squares += tap * tap;
        }
    mean /= 9.0;
    float4 deviation = sqrt(max(squares / 9.0 - mean * mean, 0.0));

    // Where was this piece of cloud last frame?
    float2 uv = (pixel + 0.5) * p_inv_size;
    float3 camera = g_frame.camera_position.xyz;
    float3 direction = normalize(world_from_depth(uv, 0.5) - camera);
    float3 position = camera + direction * (distance_texture[pixel] * 1000.0);
    float4 previous_clip = mul(g_frame.prev_view_proj_no_jitter, float4(position, 1.0));
    float2 previous_uv = ndc_to_uv(previous_clip.xy / previous_clip.w);
    if (previous_clip.w <= 0.0 || any(previous_uv < 0.0) || any(previous_uv > 1.0))
    {
        out_color[pixel] = current;
        return;
    }

    Texture2D<float4> history_texture = ResourceDescriptorHeap[p_history];
    float4 history = history_texture.SampleLevel(g_linear_clamp, previous_uv, 0.0);
    history = clamp(history, mean - deviation * 1.5, mean + deviation * 1.5);
    out_color[pixel] = lerp(history, current, 0.1);
}
