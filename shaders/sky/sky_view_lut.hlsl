// Renders the sky as seen from the camera into a small panorama. Looking the
// sky up in this table is what makes it affordable for every pixel and every
// ray that leaves the scene.
#include "sky/atmosphere.hlsl"

cbuffer Pass : register(b2)
{
    uint p_output; // RWTexture2D<float4>, radiance in nits
    uint p_pad0;
    uint p_pad1;
    uint p_pad2;
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    RWTexture2D<float4> output = ResourceDescriptorHeap[p_output];
    float radius = atmosphere_radius(g_frame.camera_position.xyz);
    float3 direction = sky_view_lut_direction((id.xy + 0.5) / SKY_VIEW_LUT_SIZE, radius);
    float3 sun_direction = g_frame.sun_direction.xyz;
    float3 origin = float3(0.0, radius, 0.0);

    bool hits_ground = ray_hits_ground(radius, direction.y);
    float distance = distance_to_boundary(radius, direction.y);
    AtmosphereSample sky = march_atmosphere(origin, direction, distance, sun_direction, 32, 0.3);
    float3 radiance = sky.inscatter;
    if (hits_ground)
    {
        // The planet's surface far below the horizon, lit by sun and sky.
        float3 position = origin + direction * distance;
        float3 normal = normalize(position);
        float sun_mu = dot(normal, sun_direction);
        float3 irradiance = sun_transmittance(GROUND_RADIUS, sun_mu) * saturate(sun_mu)
                          + multiple_scattering(GROUND_RADIUS, sun_mu) * PI;
        radiance += sky.transmittance * irradiance * GROUND_ALBEDO / PI;
    }
    output[id.xy] = float4(radiance * g_frame.sun_illuminance.rgb, 1.0);
}
