// Builds one mip level of the ocean's textures from the level above it, by
// averaging each 2x2 block. The mip chain is what lets a coarse mesh or a
// distant pixel sample the ocean without the fine waves turning into noise.
//
// Compiled twice: for a cascade's displacement and derivatives textures
// together, and with FOAM_MIPS for the foam texture.
#include "core/bindings.hlsl"

cbuffer Pass : register(b2)
{
    uint p_in_a;  // RWTexture2D, mip n
    uint p_in_b;  // RWTexture2D, mip n (unused for foam)
    uint p_out_a; // RWTexture2D, mip n + 1
    uint p_out_b; // RWTexture2D, mip n + 1 (unused for foam)
};

#ifdef FOAM_MIPS
#define TEXEL float
#else
#define TEXEL float4
#endif

TEXEL average(RWTexture2D<TEXEL> source, uint2 corner)
{
    return 0.25 * (source[corner] + source[corner + uint2(1, 0)] + source[corner + uint2(0, 1)] + source[corner + uint2(1, 1)]);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    RWTexture2D<TEXEL> in_a = ResourceDescriptorHeap[p_in_a];
    RWTexture2D<TEXEL> out_a = ResourceDescriptorHeap[p_out_a];
    out_a[id.xy] = average(in_a, id.xy * 2);
#ifndef FOAM_MIPS
    RWTexture2D<TEXEL> in_b = ResourceDescriptorHeap[p_in_b];
    RWTexture2D<TEXEL> out_b = ResourceDescriptorHeap[p_out_b];
    out_b[id.xy] = average(in_b, id.xy * 2);
#endif
}
