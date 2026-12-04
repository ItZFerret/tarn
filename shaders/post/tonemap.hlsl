// The last pass: adds bloom, applies the tone curve and writes
// display-encoded color to the back buffer.
//
// SDR (the default): the AgX curve, written as sRGB-encoded 8-bit color.
// HDR (compiled with TONEMAP_HDR, for an HDR10 back buffer): scene light
// up to about paper white is shown as is, at p_paper_white nits, and
// brighter light rolls off smoothly toward the display's peak (p_peak
// nits), written as Rec. 2020 color encoded with the PQ curve.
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
    float p_paper_white;    // HDR: nits for an exposed value of 1 (a white page)
    float p_peak;           // HDR: the display's brightest, in nits
    float2 p_pad2;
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

// In dim light the eye's rods take over from its cones: colors fade and what
// is left shifts toward blue (the Purkinje effect). `color` is pre-exposed.
float3 night_vision(float3 color)
{
    float nits = luminance(color) / g_frame.exposure;
    float rods = 1.0 - smoothstep(-2.6, 0.3, log10(max(nits, 1e-6)));
    float3 scotopic = luminance(color) * float3(0.72, 0.87, 1.2);
    return lerp(color, scotopic, rods * 0.85);
}

// Scene light (exposed: middle gray is about 0.18) to light relative to
// paper white, for an HDR display p_peak / p_paper_white times brighter
// than paper white. Shades of color keep their hue; the brightest drift
// toward white as they near the peak, as they would on film.
float3 hdr_tone(float3 color)
{
    float headroom = max(p_peak / p_paper_white, 1.0);
    float brightest = max3(color);
    if (brightest <= 0.0)
        return 0.0;
    // Linear through the midtones; a shoulder approaching the headroom.
    float shoulder = brightest / (1.0 + brightest / headroom);
    float3 toned = color * (shoulder / brightest);
    float luma = luminance(toned);
    toned = luma + p_saturation * (toned - luma);
    float whiten = smoothstep(0.35, 1.0, shoulder / headroom);
    return max(lerp(toned, shoulder, whiten * 0.7), 0.0);
}

// Linear Rec. 709 to linear Rec. 2020 (BT.2087).
float3 rec709_to_rec2020(float3 color)
{
    static const float3x3 m = float3x3(
        0.627404, 0.329283, 0.043313,
        0.069097, 0.919540, 0.011362,
        0.016391, 0.088013, 0.895595);
    return mul(m, color);
}

// Absolute luminance in nits to the PQ curve (SMPTE ST 2084).
float3 pq_encode(float3 nits)
{
    static const float m1 = 0.1593017578125;
    static const float m2 = 78.84375;
    static const float c1 = 0.8359375;
    static const float c2 = 18.8515625;
    static const float c3 = 18.6875;
    float3 y = pow(saturate(nits / 10000.0), m1);
    return pow((c1 + c2 * y) / (1.0 + c3 * y), m2);
}

float4 ps_main(FullscreenVertex input) : SV_Target0
{
    Texture2D<float4> scene = ResourceDescriptorHeap[p_input];
    Texture2D<float4> bloom = ResourceDescriptorHeap[p_bloom];
    float3 color = scene.SampleLevel(g_linear_clamp, input.uv, 0.0).rgb;
    color = lerp(color, bloom.SampleLevel(g_linear_clamp, input.uv, 0.0).rgb, p_bloom_strength);
    uint2 pixel = uint2(input.position.xy);
    float noise = (pcg(pixel.x + pcg(pixel.y)) >> 8) * (1.0 / 16777216.0);
#ifdef TONEMAP_HDR
    if (p_tonemap == 1)
        color = hdr_tone(night_vision(color) * p_exposure);
    else
        color = saturate(color * p_exposure);
    color = pq_encode(rec709_to_rec2020(color) * p_paper_white);
    // Break up banding with one LSB (of ten bits) of noise.
    return float4(color + (noise - 0.5) / 1023.0, 1.0);
#else
    if (p_tonemap == 1)
        color = agx(night_vision(color) * p_exposure);
    else
        color = srgb_encode(saturate(color * p_exposure));
    // Break up banding in smooth gradients with one LSB of noise.
    return float4(color + (noise - 0.5) / 255.0, 1.0);
#endif
}
