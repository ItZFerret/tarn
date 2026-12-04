// Built-in denoiser, step 1: accumulate each lighting signal over time.
//
// Each pixel finds where its surface was last frame (motion vectors), checks
// that the history there really belongs to the same surface (depth and normal
// agree), and blends this frame's noisy sample into it. The longer a pixel's
// history, the less each new sample counts.
#include "geometry/gbuffer_output.hlsl"

cbuffer Pass : register(b2)
{
    GBufferIndices p_gbuffer;
    uint p_noisy_visibility;
    uint p_noisy_diffuse;
    uint p_noisy_specular;
    uint p_history_visibility;
    uint p_history_diffuse;  // a = history length in frames
    uint p_history_specular;
    uint p_prev_depth;       // view depth last frame
    uint p_prev_normal;      // normal_roughness last frame
    uint p_out_visibility;
    uint p_out_diffuse;
    uint p_out_specular;
    uint p_out_depth;        // view depth this frame, for next frame's check
    uint p_has_history;
    uint p_pad0;
    uint p_pad1;
    uint p_pad2;
};

static const float MAX_DIFFUSE_HISTORY = 48.0;
static const float MAX_VISIBILITY_HISTORY = 10.0;

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    uint2 size = uint2(g_frame.render_size.xy);
    if (any(pixel >= size))
        return;

    Texture2D<float> depth_texture = ResourceDescriptorHeap[p_gbuffer.depth];
    Texture2D<float4> normal_texture = ResourceDescriptorHeap[p_gbuffer.normal_roughness];
    Texture2D<float4> motion_texture = ResourceDescriptorHeap[p_gbuffer.motion];
    Texture2D<float> noisy_visibility = ResourceDescriptorHeap[p_noisy_visibility];
    Texture2D<float4> noisy_diffuse = ResourceDescriptorHeap[p_noisy_diffuse];
    Texture2D<float4> noisy_specular = ResourceDescriptorHeap[p_noisy_specular];
    RWTexture2D<float> out_visibility = ResourceDescriptorHeap[p_out_visibility];
    RWTexture2D<float4> out_diffuse = ResourceDescriptorHeap[p_out_diffuse];
    RWTexture2D<float4> out_specular = ResourceDescriptorHeap[p_out_specular];
    RWTexture2D<float> out_depth = ResourceDescriptorHeap[p_out_depth];

    float depth = depth_texture[pixel];
    if (depth <= 0.0)
    {
        out_visibility[pixel] = 1.0;
        out_diffuse[pixel] = 0.0;
        out_specular[pixel] = 0.0;
        out_depth[pixel] = 1.0e9;
        return;
    }
    float view_depth = linear_depth(depth);
    float4 normal_roughness = normal_texture[pixel];
    float3 normal = decode_octahedral(normal_roughness.xy);
    float roughness = normal_roughness.z;
    out_depth[pixel] = view_depth;

    float visibility = noisy_visibility[pixel];
    float4 diffuse = noisy_diffuse[pixel];
    float4 specular = noisy_specular[pixel];

    float history_visibility = 0.0;
    float4 history_diffuse = 0.0;
    float3 history_specular = 0.0;
    float weight_sum = 0.0;
    if (p_has_history != 0)
    {
        Texture2D<float> prev_depth = ResourceDescriptorHeap[p_prev_depth];
        Texture2D<float4> prev_normal = ResourceDescriptorHeap[p_prev_normal];
        Texture2D<float> hist_visibility = ResourceDescriptorHeap[p_history_visibility];
        Texture2D<float4> hist_diffuse = ResourceDescriptorHeap[p_history_diffuse];
        Texture2D<float4> hist_specular = ResourceDescriptorHeap[p_history_specular];

        float3 motion = motion_texture[pixel].xyz;
        float2 uv = (pixel + 0.5) * g_frame.render_size.zw;
        float2 prev_position = (uv + motion.xy) * g_frame.render_size.xy - 0.5;
        float expected_depth = view_depth + motion.z;
        int2 base = int2(floor(prev_position));
        float2 f = prev_position - base;

        // Bilinear filter over the four nearest history pixels, skipping any
        // that belong to a different surface.
        for (int i = 0; i < 4; i++)
        {
            int2 tap = base + int2(i & 1, i >> 1);
            if (any(tap < 0) || any(tap >= int2(size)))
                continue;
            float tap_depth = prev_depth[tap];
            float3 tap_normal = decode_octahedral(prev_normal[tap].xy);
            if (abs(tap_depth - expected_depth) > 0.04 * expected_depth + 0.01 || dot(tap_normal, normal) < 0.85)
                continue;
            float w = ((i & 1) ? f.x : 1.0 - f.x) * ((i >> 1) ? f.y : 1.0 - f.y);
            history_visibility += hist_visibility[tap] * w;
            history_diffuse += hist_diffuse[tap] * w;
            history_specular += hist_specular[tap].rgb * w;
            weight_sum += w;
        }
    }

    float length = 0.0;
    if (weight_sum > 0.05)
    {
        history_visibility /= weight_sum;
        history_diffuse /= weight_sum;
        history_specular /= weight_sum;
        length = history_diffuse.a;
    }
    length = min(length + 1.0, MAX_DIFFUSE_HISTORY);

    // Reflections on smooth surfaces move differently from the surface
    // itself, so they are given a shorter memory to limit ghosting.
    float specular_length = min(length, lerp(6.0, MAX_DIFFUSE_HISTORY, saturate(roughness * 1.5)));
    float visibility_length = min(length, MAX_VISIBILITY_HISTORY);

    out_diffuse[pixel] = float4(lerp(history_diffuse.rgb, diffuse.rgb, 1.0 / length), length);
    out_specular[pixel] = float4(lerp(history_specular, specular.rgb, 1.0 / specular_length), specular.a);
    out_visibility[pixel] = lerp(history_visibility, visibility, 1.0 / visibility_length);
}
