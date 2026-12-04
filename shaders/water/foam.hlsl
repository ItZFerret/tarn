// Tracks foam on the ocean.
//
// Foam appears where the surface folds over itself: where the horizontal
// motion of the waves squeezes the water so hard that neighboring points
// would swap places, which is what a breaking crest is. The squeeze is
// measured by the Jacobian of the displacement (1 = undisturbed, 0 = folded),
// summed over all cascades, because it takes ripples riding on a swell to
// break. Foam then lingers and fades over a few seconds, leaving streaks
// behind the crests.
//
// The foam texture covers the largest cascade's tile. The smaller tiles fit
// into it a whole number of times, so the result still repeats seamlessly.
#include "water/ocean_common.hlsl"

cbuffer Pass : register(b2)
{
    OceanConstants p_ocean;
    uint p_foam;      // RWTexture2D<float>
    float p_size;     // texels per side
    float p_decay;    // fraction of foam that survives this frame
    float p_bias;     // crests squeezed below this fraction of their rest width break
    float p_amount;
    float p_pad0;
    float p_pad1;
    float p_pad2;
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    RWTexture2D<float> foam = ResourceDescriptorHeap[p_foam];
    float tile = p_ocean.cascades[0].length;
    float texel = tile / p_size;
    float2 xz = (id.xy + 0.5) * texel;

    float2 stretch = 1.0;
    float shear = 0.0;
    for (uint i = 0; i < OCEAN_CASCADES; i++)
    {
        OceanCascade cascade = p_ocean.cascades[i];
        float lod = log2(max(texel / cascade.texel, 1.0));
        float weight = ocean_cascade_weight(cascade, lod);
        if (weight <= 0.0)
            continue;
        Texture2D<float4> displacement = ResourceDescriptorHeap[cascade.displacement];
        Texture2D<float4> derivatives = ResourceDescriptorHeap[cascade.derivatives];
        float2 uv = xz / cascade.length;
        stretch += derivatives.SampleLevel(g_linear_wrap, uv, lod).zw * weight;
        shear += displacement.SampleLevel(g_linear_wrap, uv, lod).w * weight;
    }
    float jacobian = stretch.x * stretch.y - shear * shear;

    float value = foam[id.xy] * p_decay;
    value = max(value, saturate((p_bias - jacobian) * p_amount));
    foam[id.xy] = isnan(value) ? 0.0 : value;
}
