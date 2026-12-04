// Puts the frame's lighting together: analytic sun reflection scaled by the
// denoised shadow, plus denoised indirect light multiplied back by the
// surface's albedo, plus emission; sky where there is no surface. Under
// water, sunlight is focused into caustics and both it and skylight are
// dimmed by the water above (see water/underwater.hlsl).
#include "geometry/gbuffer_output.hlsl"
#include "sky/sky.hlsl"
#include "water/underwater.hlsl"

cbuffer Pass : register(b2)
{
    GBufferIndices p_gbuffer;
    uint p_visibility; // Texture2D<float>
    uint p_diffuse;    // Texture2D<float4>
    uint p_specular;   // Texture2D<float4>
    uint p_output;     // RWTexture2D<float4>, exposed scene radiance
    uint p_debug_view;
    uint p_clouds;         // Texture2D<float4>, half resolution, or INVALID_INDEX
    uint p_cloud_distance; // Texture2D<float>, kilometers
    uint p_local_lights;   // Texture2D<float4>, exposed direct light from local lights (lighting/restir.hlsl), or INVALID_INDEX
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= uint2(g_frame.render_size.xy)))
        return;
    RWTexture2D<float4> output = ResourceDescriptorHeap[p_output];
    Texture2D<float> visibility_texture = ResourceDescriptorHeap[p_visibility];
    Texture2D<float4> diffuse_texture = ResourceDescriptorHeap[p_diffuse];
    Texture2D<float4> specular_texture = ResourceDescriptorHeap[p_specular];

    float2 uv = (pixel + 0.5) * g_frame.render_size.zw;
    Surface surface;
    float depth;
    if (!load_gbuffer(p_gbuffer, pixel, surface, depth))
    {
        float3 direction = normalize(world_from_depth(uv, 0.5) - g_frame.camera_position.xyz);
        float4 clouds = clouds_in_front(p_clouds, p_cloud_distance, uv, 1.0e9);
        float3 sky = atmosphere_radiance(direction) + celestial_radiance(direction);
        output[pixel] = float4(expose(sky * clouds.a + clouds.rgb), 1.0);
        return;
    }

    float3 view = normalize(g_frame.camera_position.xyz - surface.position);
    float visibility = visibility_texture[pixel];
    float3 indirect_diffuse = unexpose(diffuse_texture[pixel].rgb);
    float3 indirect_specular = unexpose(specular_texture[pixel].rgb);

    BrdfEval sun = evaluate_brdf(surface, view, g_frame.sun_direction.xyz);
    float3 specular_albedo = specular_albedo_estimate(surface.f0, surface.roughness, max(dot(surface.normal, view), 1e-4));

    float3 radiance = (sun.diffuse + sun.specular) * sun_illuminance(surface.position) * visibility * underwater_sunlight(surface.position);
    float3 indirect = surface.diffuse_albedo * (1.0 - specular_albedo) * indirect_diffuse + specular_albedo * indirect_specular;
    radiance += indirect * underwater_skylight(surface.position);
    radiance += surface.emissive;
    if (p_local_lights != INVALID_INDEX)
    {
        Texture2D<float4> local_lights = ResourceDescriptorHeap[p_local_lights];
        radiance += unexpose(local_lights[pixel].rgb);
    }
    float surface_distance = distance(g_frame.camera_position.xyz, surface.position);
    radiance = apply_aerial_perspective(radiance, uv, surface_distance);
    float4 clouds = clouds_in_front(p_clouds, p_cloud_distance, uv, surface_distance);
    radiance = radiance * clouds.a + clouds.rgb;

    float scale = 1.0 / g_frame.exposure;
    if (p_debug_view == 1) radiance = surface.diffuse_albedo * scale;
    if (p_debug_view == 2) radiance = (surface.normal * 0.5 + 0.5) * scale;
    if (p_debug_view == 3) radiance = surface.roughness * scale;
    if (p_debug_view == 4) radiance = frac(linear_depth(depth) * 0.1) * scale;
    if (p_debug_view == 5)
    {
        Texture2D<float4> motion = ResourceDescriptorHeap[p_gbuffer.motion];
        radiance = float3(abs(motion[pixel].xy) * 50.0, 0.0) * scale;
    }
    if (p_debug_view == 6) radiance = visibility * scale;
    if (p_debug_view == 7) radiance = indirect_diffuse;
    if (p_debug_view == 8) radiance = indirect_specular;
    output[pixel] = float4(expose(radiance), 1.0);
}
