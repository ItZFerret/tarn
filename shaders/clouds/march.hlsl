// Ray-marches the clouds the camera sees, at half resolution. The result is
// noisy; clouds/temporal.hlsl smooths it over time.
#include "clouds/clouds.hlsl"

cbuffer Pass : register(b2)
{
    uint p_depth;        // Texture2D<float>, full-resolution depth buffer, or INVALID_INDEX
    uint p_out_color;    // RWTexture2D<float4>: rgb = radiance, a = transmittance
    uint p_out_distance; // RWTexture2D<float>: distance to the cloud in kilometers
    uint p_pad;
    float2 p_size;       // this pass's resolution
    float2 p_inv_size;
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= uint2(p_size)))
        return;
    RWTexture2D<float4> out_color = ResourceDescriptorHeap[p_out_color];
    RWTexture2D<float> out_distance = ResourceDescriptorHeap[p_out_distance];

    float2 uv = (pixel + 0.5) * p_inv_size;
    float3 origin = g_frame.camera_position.xyz;
    float3 direction = normalize(world_from_depth(uv, 0.5) - origin);

    // Stop at solid ground: the farthest surface under this half-res pixel.
    float max_distance = 1.0e9;
    if (p_depth != INVALID_INDEX)
    {
        Texture2D<float> depth_texture = ResourceDescriptorHeap[p_depth];
        float4 depths = depth_texture.GatherRed(g_point_clamp, uv);
        float depth = min(min(depths.x, depths.y), min(depths.z, depths.w));
        if (depth > 0.0)
            max_distance = distance(world_from_depth(uv, depth), origin);
    }

    float jitter = interleaved_gradient_noise(pixel, g_frame.frame_index);
    CloudResult clouds = march_clouds(origin, direction, max_distance, jitter, 72);
    out_color[pixel] = float4(clouds.radiance, clouds.transmittance);
    out_distance[pixel] = clouds.distance * 1e-3;
}
