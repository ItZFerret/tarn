// Fills the aerial perspective volume: for a grid of directions and
// distances in front of the camera, the haze light added on the way to the
// eye and the fraction of the scene behind it that still gets through. This
// is what makes distant mountains fade to blue.
#include "sky/sky.hlsl"

cbuffer Pass : register(b2)
{
    uint p_output; // RWTexture3D<float4>: rgb = in-scattered radiance (nits), a = transmittance
    uint p_pad0;
    uint p_pad1;
    uint p_pad2;
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    RWTexture3D<float4> output = ResourceDescriptorHeap[p_output];
    float2 uv = (id.xy + 0.5) / AERIAL_VOLUME_SIZE;
    float3 camera = g_frame.camera_position.xyz;
    float3 direction = normalize(world_from_depth(uv, 0.5) - camera);
    float3 sun_direction = g_frame.sun_direction.xyz;
    float3 origin = float3(0.0, atmosphere_radius(camera), 0.0);
    float range = g_frame.atmosphere.w * 1e-3; // kilometers

    float cos_sun = dot(direction, sun_direction);
    float phase_rayleigh = rayleigh_phase(cos_sun);
    float phase_mie = mie_phase(cos_sun);

    float3 inscatter = 0.0;
    float3 transmittance = 1.0;
    float previous = 0.0;
    for (uint slice = 0; slice < uint(AERIAL_VOLUME_SIZE); slice++)
    {
        // Slices crowd toward the camera, where haze changes fastest on screen.
        float w = (slice + 1.0) / AERIAL_VOLUME_SIZE;
        float t = w * w * range;
        const int STEPS = 2;
        float dt = (t - previous) / STEPS;
        for (int s = 0; s < STEPS; s++)
        {
            float3 position = origin + direction * (previous + (s + 0.5) * dt);
            float radius = max(length(position), GROUND_RADIUS + 1e-3);
            float sun_mu = dot(position, sun_direction) / radius;
            Medium medium = sample_medium(radius);
            // Cloud shadows cut shafts into the haze ("god rays").
            float3 world = camera + direction * ((previous + (s + 0.5) * dt) * 1000.0);
            float3 sunlight = sun_transmittance(radius, sun_mu) * cloud_shadow(world);
            float3 scattered = sunlight * (medium.rayleigh * phase_rayleigh + medium.mie * phase_mie)
                             + multiple_scattering(radius, sun_mu) * medium.scattering;
            float3 step_transmittance = exp(-medium.extinction * dt);
            inscatter += transmittance * (scattered - scattered * step_transmittance) / max(medium.extinction, 1e-9);
            transmittance *= step_transmittance;
        }
        previous = t;
        output[uint3(id.xy, slice)] = float4(inscatter * g_frame.sun_illuminance.rgb, dot(transmittance, 1.0 / 3.0));
    }
}
