// The last pass: adds bloom, applies the AgX tone curve and writes
// display-encoded color to the back buffer.
#include "core/frame.hlsl"
#include "core/fullscreen.hlsl"

cbuffer Pass : register(b2)
{
    uint p_input;           // Texture2D<float4>, the frame at display resolution
    uint p_bloom;           // Texture2D<float4>, the frame blurred (post/bloom.hlsl)
    uint p_tonemap;         // 0 = off (debug views), 1 = AgX
    uint p_pad;
    float p_saturation;     // 1 = neutral
    float p_contrast;       // 1 = neutral
    float p_bloom_strength; // fraction of the blurred frame mixed in
    float p_exposure;       // what the input still has to be multiplied by
};

// AgX (Troy Sobotka), minimal fit by Benjamin Wrensch.
float3 agx_contrast_approx(float3 x)
{
    float3 x2 = x * x;
    float3 x4 = x2 * x2;
    return 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x - 0.00232;
}

float3 agx(float3 color)
{
    static const float3x3 inset = float3x3(
        0.842479062253094, 0.0423282422610123, 0.0423756549057051,
        0.0784335999999992, 0.878468636469772, 0.0784336,
        0.0792237451477643, 0.0791661274605434, 0.879142973793104);
    static const float3x3 outset = float3x3(
        1.19687900512017, -0.0528968517574562, -0.0529716355144438,
        -0.0980208811401368, 1.15190312990417, -0.0980434501171241,
        -0.0990297440797205, -0.0989611768448433, 1.15107367264116);
    static const float min_ev = -12.47393;
    static const float max_ev = 4.026069;

    color = mul(color, inset);
    color = clamp(log2(max(color, 1e-10)), min_ev, max_ev);
    color = (color - min_ev) / (max_ev - min_ev);
    color = agx_contrast_approx(color);

    // Look: contrast and saturation, applied in the curve's log-like space.
    float luma = luminance(color);
    color = pow(max(color, 0.0), p_contrast);
    color = luma + p_saturation * (color - luma);

    // The result is already display encoded (gamma 2.2), which is what the
    // back buffer wants.
    return saturate(mul(color, outset));
}

float4 ps_main(FullscreenVertex input) : SV_Target0
{
    Texture2D<float4> scene = ResourceDescriptorHeap[p_input];
    Texture2D<float4> bloom = ResourceDescriptorHeap[p_bloom];
    float3 color = scene.SampleLevel(g_linear_clamp, input.uv, 0.0).rgb;
    color = lerp(color, bloom.SampleLevel(g_linear_clamp, input.uv, 0.0).rgb, p_bloom_strength) * p_exposure;
    color = p_tonemap == 1 ? agx(color) : srgb_encode(saturate(color));
    // Break up banding in smooth gradients with one LSB of noise.
    uint2 pixel = uint2(input.position.xy);
    float noise = (pcg(pixel.x + pcg(pixel.y)) >> 8) * (1.0 / 16777216.0);
    return float4(color + (noise - 0.5) / 255.0, 1.0);
}
