// Renders the cloud shadow map: for a square of ground around the camera,
// how much sunlight gets through the cloud layer. Looked up by
// cloud_shadow() in sky/sky.hlsl whenever sunlight is computed.
#include "clouds/clouds.hlsl"

cbuffer Pass : register(b2)
{
    uint p_output; // RWTexture2D<float>
    uint p_pad0;
    uint p_pad1;
    uint p_pad2;
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    RWTexture2D<float> output = ResourceDescriptorHeap[p_output];
    float2 uv = (id.xy + 0.5) / CLOUD_SHADOW_SIZE;
    // A point at the bottom of the cloud layer...
    float2 xz = g_frame.cloud_shadow.xy + (uv - 0.5) / g_frame.cloud_shadow.z;
    float3 position = float3(xz.x, g_frame.cloud_layer.x, xz.y);
    // ...and the path from there up through the layer toward the sun.
    float3 sun = g_frame.sun_direction.xyz;
    float thickness = g_frame.cloud_layer.y - g_frame.cloud_layer.x;
    float path = thickness / max(sun.y, 0.12);
    const int STEPS = 12;
    float depth = 0.0;
    for (int i = 0; i < STEPS; i++)
        depth += cloud_density(position + sun * ((i + 0.5) / STEPS * path), false);
    depth *= path / STEPS * CLOUD_EXTINCTION * g_frame.cloud_layer.w;
    // Thick clouds still pass some light on through multiple scattering.
    output[id.xy] = max(exp(-depth), 0.12 * exp(-depth * 0.12));
}
