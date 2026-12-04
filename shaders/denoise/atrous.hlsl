// Built-in denoiser, step 2: an edge-stopping blur ("a-trous" wavelet filter).
//
// Run several times with a doubling step so a small kernel covers a wide
// area. Neighbors only contribute if they lie on the same surface (close to
// the center pixel's tangent plane, with a similar normal). Pixels with a
// short history are blurred harder; well-converged ones are left alone.
#include "geometry/gbuffer_output.hlsl"

cbuffer Pass : register(b2)
{
    GBufferIndices p_gbuffer;
    uint p_in_visibility;
    uint p_in_diffuse;
    uint p_in_specular;
    uint p_out_visibility;
    uint p_out_diffuse;
    uint p_out_specular;
    uint p_step;
    uint p_pad;
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    int2 pixel = id.xy;
    int2 size = int2(g_frame.render_size.xy);
    if (any(pixel >= size))
        return;

    Texture2D<float> depth_texture = ResourceDescriptorHeap[p_gbuffer.depth];
    Texture2D<float4> normal_texture = ResourceDescriptorHeap[p_gbuffer.normal_roughness];
    Texture2D<float> in_visibility = ResourceDescriptorHeap[p_in_visibility];
    Texture2D<float4> in_diffuse = ResourceDescriptorHeap[p_in_diffuse];
    Texture2D<float4> in_specular = ResourceDescriptorHeap[p_in_specular];
    RWTexture2D<float> out_visibility = ResourceDescriptorHeap[p_out_visibility];
    RWTexture2D<float4> out_diffuse = ResourceDescriptorHeap[p_out_diffuse];
    RWTexture2D<float4> out_specular = ResourceDescriptorHeap[p_out_specular];

    float center_visibility = in_visibility[pixel];
    float4 center_diffuse = in_diffuse[pixel];
    float4 center_specular = in_specular[pixel];
    float depth = depth_texture[pixel];
    if (depth <= 0.0)
    {
        out_visibility[pixel] = center_visibility;
        out_diffuse[pixel] = center_diffuse;
        out_specular[pixel] = center_specular;
        return;
    }

    float4 normal_roughness = normal_texture[pixel];
    float3 normal = decode_octahedral(normal_roughness.xy);
    float roughness = normal_roughness.z;
    float2 uv = (pixel + 0.5) * g_frame.render_size.zw;
    float3 position = world_from_depth(uv, depth);
    float view_depth = linear_depth(depth);
    // How far off the center's tangent plane a neighbor may be: about one
    // pixel's footprint at this distance, times the step.
    float plane_tolerance = view_depth * g_frame.render_size.w * 2.0 * p_step + 1e-3;

    // Trust in the center pixel grows with its history length.
    float history = center_diffuse.a;
    float confidence = saturate(history / 32.0);
    float diffuse_sigma = lerp(8.0, 0.6, confidence);
    float center_luma = luminance(center_diffuse.rgb);
    // Smooth surfaces keep their reflections sharp.
    float specular_blur = saturate(roughness * 3.0 - 0.15);

    static const float kernel[3] = { 0.375, 0.25, 0.0625 };
    float visibility_sum = center_visibility * kernel[0] * kernel[0];
    float3 diffuse_sum = center_diffuse.rgb * kernel[0] * kernel[0];
    float3 specular_sum = center_specular.rgb * kernel[0] * kernel[0];
    float visibility_weight = kernel[0] * kernel[0];
    float diffuse_weight = visibility_weight;
    float specular_weight = visibility_weight;

    for (int y = -2; y <= 2; y++)
    {
        for (int x = -2; x <= 2; x++)
        {
            if (x == 0 && y == 0)
                continue;
            int2 tap = pixel + int2(x, y) * int(p_step);
            if (any(tap < 0) || any(tap >= size))
                continue;
            float tap_depth = depth_texture[tap];
            if (tap_depth <= 0.0)
                continue;
            float3 tap_normal = decode_octahedral(normal_texture[tap].xy);
            float3 tap_position = world_from_depth((tap + 0.5) * g_frame.render_size.zw, tap_depth);

            float w = kernel[abs(x)] * kernel[abs(y)];
            w *= exp(-abs(dot(normal, tap_position - position)) / plane_tolerance);
            w *= pow(saturate(dot(normal, tap_normal)), 32.0);

            float4 tap_diffuse = in_diffuse[tap];
            float luma_difference = abs(luminance(tap_diffuse.rgb) - center_luma) / (center_luma + 1.0);
            float wd = w * exp(-luma_difference / diffuse_sigma);
            diffuse_sum += tap_diffuse.rgb * wd;
            diffuse_weight += wd;

            float ws = w * specular_blur;
            specular_sum += in_specular[tap].rgb * ws;
            specular_weight += ws;

            // Shadows: only smooth out penumbra noise. Values far from the
            // center's are across a shadow edge and stay out, and the wide
            // passes skip shadows altogether so contact shadows stay crisp.
            float tap_visibility = in_visibility[tap];
            float wv = p_step > 2 ? 0.0 : w * exp(-abs(tap_visibility - center_visibility) / 0.2);
            visibility_sum += tap_visibility * wv;
            visibility_weight += wv;
        }
    }

    out_visibility[pixel] = visibility_sum / visibility_weight;
    out_diffuse[pixel] = float4(diffuse_sum / diffuse_weight, center_diffuse.a);
    out_specular[pixel] = float4(specular_sum / specular_weight, center_specular.a);
}
