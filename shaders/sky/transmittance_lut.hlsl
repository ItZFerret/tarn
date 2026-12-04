// Fills the transmittance table: for every altitude and direction, the
// fraction of light that survives the trip out of the atmosphere.
#include "sky/atmosphere.hlsl"

cbuffer Pass : register(b2)
{
    uint p_output; // RWTexture2D<float4>
    uint p_pad0;
    uint p_pad1;
    uint p_pad2;
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    RWTexture2D<float4> output = ResourceDescriptorHeap[p_output];
    float radius, mu;
    transmittance_lut_params((id.xy + 0.5) / TRANSMITTANCE_LUT_SIZE, radius, mu);

    float distance = max(distance_to_sphere(radius, mu, ATMOSPHERE_RADIUS, false), 0.0);
    const int STEPS = 40;
    float dt = distance / STEPS;
    float3 optical_depth = 0.0;
    for (int i = 0; i < STEPS; i++)
    {
        float t = (i + 0.5) * dt;
        float sample_radius = sqrt(radius * radius + t * t + 2.0 * radius * mu * t);
        optical_depth += sample_medium(sample_radius).extinction * dt;
    }
    output[id.xy] = float4(exp(-optical_depth), 1.0);
}
