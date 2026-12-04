// One stage of an inverse fast Fourier transform, over rows or columns.
//
// A 2D FFT of size N is log2(N) of these stages over rows followed by
// log2(N) over columns, each reading the previous stage's output. This is
// the classic iterative radix-2 algorithm: stage s combines pairs of values
// 2^s apart ("butterflies"); the first stage also reads its input in
// bit-reversed order, which is what lets every later stage work in place.
// Two textures of two complex numbers each are transformed at once.
#include "core/bindings.hlsl"
#include "core/math.hlsl"

cbuffer Pass : register(b2)
{
    uint p_in_a;     // Texture2D<float4>
    uint p_in_b;     // Texture2D<float4>
    uint p_out_a;    // RWTexture2D<float4>
    uint p_out_b;    // RWTexture2D<float4>
    uint p_stage;    // 0 .. log2(size) - 1
    uint p_vertical; // 0 = along rows, 1 = along columns
    uint p_bits;     // log2(size)
    uint p_pad;
};

float2 complex_multiply(float2 a, float2 b)
{
    return float2(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}

float4 multiply_pair(float4 value, float2 w)
{
    return float4(complex_multiply(value.xy, w), complex_multiply(value.zw, w));
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    Texture2D<float4> in_a = ResourceDescriptorHeap[p_in_a];
    Texture2D<float4> in_b = ResourceDescriptorHeap[p_in_b];
    RWTexture2D<float4> out_a = ResourceDescriptorHeap[p_out_a];
    RWTexture2D<float4> out_b = ResourceDescriptorHeap[p_out_b];

    uint index = p_vertical != 0 ? id.y : id.x;
    uint span = 1u << p_stage;
    uint group = span << 1;
    uint within = index & (group - 1);
    bool upper = within < span;
    uint k = upper ? within : within - span;
    uint first = index - within + k;
    uint second = first + span;
    if (p_stage == 0)
    {
        first = reversebits(first) >> (32 - p_bits);
        second = reversebits(second) >> (32 - p_bits);
    }
    uint2 first_texel = p_vertical != 0 ? uint2(id.x, first) : uint2(first, id.y);
    uint2 second_texel = p_vertical != 0 ? uint2(id.x, second) : uint2(second, id.y);

    // The "twiddle factor": a rotation by k / group of a full turn.
    float angle = TAU * k / group;
    float2 w = float2(cos(angle), sin(angle));
    if (!upper)
        w = -w;

    out_a[id.xy] = in_a[first_texel] + multiply_pair(in_a[second_texel], w);
    out_b[id.xy] = in_b[first_texel] + multiply_pair(in_b[second_texel], w);
}
