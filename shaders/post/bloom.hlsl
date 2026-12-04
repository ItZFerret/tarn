// Bloom: the soft glow around very bright things, which is how a camera
// lens (and the eye) responds to them.
//
// There is no brightness threshold. The whole image is blurred at several
// scales and a small fraction of the blur is mixed back in, so glow is
// simply proportional to brightness, as it is in a real lens. The blur is
// built by repeatedly halving the image (BLOOM_DOWNSAMPLE) and then walking
// back up, blending each level into the next larger one (BLOOM_UPSAMPLE).
// The filters are Jorge Jimenez's from "Next Generation Post Processing in
// Call of Duty: Advanced Warfare".
#include "core/frame.hlsl"

cbuffer Pass : register(b2)
{
    uint p_source;       // Texture2D<float4>: the level being filtered
    uint p_other;        // upsample only: the same-size level from the way down
    uint p_output;       // RWTexture2D<float4>
    uint p_first;        // downsample only: non-zero for the first (full-size) source
    float2 p_inv_source; // 1 / source size
    float2 p_inv_output; // 1 / output size
};

float3 fetch(Texture2D<float4> source, float2 uv, float2 offset)
{
    return source.SampleLevel(g_linear_clamp, uv + offset * p_inv_source, 0.0).rgb;
}

// Averages four samples, giving very bright ones less say when `stabilize`
// is set. Without this a single sparkling pixel flickers the whole glow.
float3 box(float3 a, float3 b, float3 c, float3 d, bool stabilize)
{
    if (!stabilize)
        return (a + b + c + d) * 0.25;
    float4 w = 1.0 / (1.0 + float4(luminance(a), luminance(b), luminance(c), luminance(d)));
    return (a * w.x + b * w.y + c * w.z + d * w.w) / (w.x + w.y + w.z + w.w);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    RWTexture2D<float4> output = ResourceDescriptorHeap[p_output];
    Texture2D<float4> source = ResourceDescriptorHeap[p_source];
    float2 uv = (id.xy + 0.5) * p_inv_output;

#ifdef BLOOM_DOWNSAMPLE
    // 13 taps arranged as five overlapping 2x2 boxes.
    float3 a = fetch(source, uv, float2(-2, -2));
    float3 b = fetch(source, uv, float2(0, -2));
    float3 c = fetch(source, uv, float2(2, -2));
    float3 d = fetch(source, uv, float2(-2, 0));
    float3 e = fetch(source, uv, float2(0, 0));
    float3 f = fetch(source, uv, float2(2, 0));
    float3 g = fetch(source, uv, float2(-2, 2));
    float3 h = fetch(source, uv, float2(0, 2));
    float3 i = fetch(source, uv, float2(2, 2));
    float3 j = fetch(source, uv, float2(-1, -1));
    float3 k = fetch(source, uv, float2(1, -1));
    float3 l = fetch(source, uv, float2(-1, 1));
    float3 m = fetch(source, uv, float2(1, 1));
    bool stabilize = p_first != 0;
    float3 color = box(j, k, l, m, stabilize) * 0.5
                 + (box(a, b, d, e, stabilize) + box(b, c, e, f, stabilize)
                  + box(d, e, g, h, stabilize) + box(e, f, h, i, stabilize)) * 0.125;
    // Anything that is not a number here would spread over the whole screen.
    output[id.xy] = float4(any(isnan(color)) || any(isinf(color)) ? 0.0 : color, 1.0);
#else
    // 3x3 tent filter of the smaller level, blended with this size's own level.
    float3 blur = fetch(source, uv, float2(-1, -1)) + fetch(source, uv, float2(1, -1))
                + fetch(source, uv, float2(-1, 1)) + fetch(source, uv, float2(1, 1));
    blur += 2.0 * (fetch(source, uv, float2(0, -1)) + fetch(source, uv, float2(-1, 0))
                 + fetch(source, uv, float2(1, 0)) + fetch(source, uv, float2(0, 1)));
    blur += 4.0 * fetch(source, uv, float2(0, 0));
    blur /= 16.0;
    Texture2D<float4> other = ResourceDescriptorHeap[p_other];
    float3 sharp = other.SampleLevel(g_linear_clamp, uv, 0.0).rgb;
    output[id.xy] = float4(lerp(sharp, blur, 0.65), 1.0);
#endif
}
