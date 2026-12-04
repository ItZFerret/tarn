// Renders the clouds as seen from the camera in every upward direction into
// a small panorama. Rays that leave the scene (reflections, bounce light)
// look the sky up here, so clouds show up in water and tint the light under
// them, without marching clouds for every ray.
#include "clouds/clouds.hlsl"

cbuffer Pass : register(b2)
{
    uint p_output; // RWTexture2D<float4>: rgb = cloud radiance, a = transmittance
    uint p_reset;  // non-zero to discard what is already in the panorama
    uint p_pad0;
    uint p_pad1;
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    RWTexture2D<float4> output = ResourceDescriptorHeap[p_output];
    float2 uv = (id.xy + 0.5) / CLOUD_ENVIRONMENT_SIZE;
    float3 direction = cloud_environment_direction(uv);
    float jitter = interleaved_gradient_noise(id.xy, g_frame.frame_index);
    CloudResult clouds = march_clouds(g_frame.camera_position.xyz, direction, 1.0e9, jitter, 40);
    float4 result = float4(clouds.radiance, clouds.transmittance);
    // Clouds drift slowly, so averaging over frames hides the noise.
    if (p_reset == 0)
        result = lerp(output[id.xy], result, 0.15);
    output[id.xy] = result;
}
