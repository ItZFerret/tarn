// Turns the inverse FFT's output into the two textures the water shaders
// sample (see water/ocean_common.hlsl).
#include "core/bindings.hlsl"
#include "core/math.hlsl"

cbuffer Pass : register(b2)
{
    uint p_in_a;             // Texture2D<float4>: x = Dx, y = Dy, z = Dz, w = dDx/dz
    uint p_in_b;             // Texture2D<float4>: x = dDy/dx, y = dDy/dz, z = dDx/dx, w = dDz/dz
    uint p_out_displacement; // RWTexture2D<float4>
    uint p_out_derivatives;  // RWTexture2D<float4>
    float p_choppiness;      // scale on horizontal displacement
    float p_pad0;
    float p_pad1;
    float p_pad2;
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    Texture2D<float4> in_a = ResourceDescriptorHeap[p_in_a];
    Texture2D<float4> in_b = ResourceDescriptorHeap[p_in_b];
    RWTexture2D<float4> out_displacement = ResourceDescriptorHeap[p_out_displacement];
    RWTexture2D<float4> out_derivatives = ResourceDescriptorHeap[p_out_derivatives];

    // The spectrum was stored with frequency zero in the middle of the
    // texture; undoing that shift is a sign flip on every other texel.
    float sign = ((id.x + id.y) & 1) != 0 ? -1.0 : 1.0;
    float4 a = in_a[id.xy] * sign;
    float4 b = in_b[id.xy] * sign;

    float lambda = p_choppiness;
    out_displacement[id.xy] = float4(lambda * a.x, a.y, lambda * a.z, lambda * a.w);
    out_derivatives[id.xy] = float4(b.xy, lambda * b.zw);
}
