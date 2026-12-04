// The view from under water: everything the camera sees is dimmed and
// tinted by the water between it and the camera, and the water itself
// glows with the light it scatters, brightest toward the sun and darker the
// deeper the camera is. Runs at render resolution after the water surfaces
// are drawn (which, seen from below, shade themselves with
// shade_water_from_below() in water/water_shading.hlsl), and does nothing
// while the camera is above the water.
//
// Pass constants: depth buffer and the exposed scene color to modify.
#include "water/water_glow.hlsl"

cbuffer Pass : register(b2)
{
    uint p_depth; // Texture2D<float>
    uint p_color; // RWTexture2D<float4>, exposed radiance
    uint p_pad0;
    uint p_pad1;
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= uint2(g_frame.render_size.xy)))
        return;
    bool fresh;
    float submersion = camera_submersion(fresh);
    if (submersion <= 0.0)
        return;

    Texture2D<float> depth_texture = ResourceDescriptorHeap[p_depth];
    RWTexture2D<float4> color = ResourceDescriptorHeap[p_color];
    float2 uv = (pixel + 0.5) * g_frame.render_size.zw;
    float3 camera = g_frame.camera_position.xyz;
    float3 direction = normalize(world_from_depth(uv, 0.5) - camera);
    float depth = depth_texture[pixel];
    float distance_to = depth > 0.0 ? length(world_from_depth(uv, depth) - camera) : 1.0e4;

    float3 transmittance = exp(-water_extinction(fresh) * distance_to);

    // The light in the water along the ray: taken at the depth of a point
    // a little way along it (looking down, the water below is darker).
    float along = min(distance_to, 8.0) * 0.5;
    float water_depth = max(submersion - direction.y * along, 0.0);
    float3 glow = water_glow(water_depth, direction, fresh);

    float3 seen = color[pixel].rgb * transmittance + expose(glow * (1.0 - transmittance));
    color[pixel] = float4(seen, 1.0);
}
