// Fills the aerial perspective volume: for a grid of directions and
// distances in front of the camera, the haze light added on the way to the
// eye and the fraction of the scene behind it that still gets through. This
// is what makes distant mountains fade to blue.
//
// Sunlight reaches the haze only where neither clouds nor the land shade it:
// with the sun low behind a ridge, the air in the ridge's shadow must not
// glow (it did: a bright Mie halo hung in front of the mountains at dawn).
// Clouds shade it by their shadow map; the land by a march over the
// heightmap toward the sun. The march is coarse and soft, which suits a
// volume of only 32 x 32 directions.
#include "sky/sky.hlsl"
#include "terrain/terrain_material.hlsl"

cbuffer Pass : register(b2)
{
    uint p_output; // RWTexture3D<float4>: rgb = in-scattered radiance (nits), a = transmittance
    uint p_pad0;
    uint p_pad1;
    uint p_pad2;
};

// How much of the sun `position` (meters, world space) sees past the land:
// 0 deep in a shadow, 1 in the open, soft in between over a penumbra of
// roughly `softness` meters near the point, widening farther out.
float haze_sun_visibility(float3 position, float softness)
{
    float3 sun = g_frame.sun_direction.xyz;
    // No landscape, or nothing sensible to test.
    if (g_frame.terrain_extent.w <= 0.0 || any(!isfinite(position)) || !isfinite(softness))
        return 1.0;
    // Above every summit, or too far off the land for its shadow to reach
    // (the march below goes 4.8 km), nothing can shade it.
    float reach = 4800.0;
    if (position.y > 3500.0 || max(abs(position.x), abs(position.z)) > g_frame.terrain_extent.x + reach)
        return 1.0;
    float visibility = 1.0;
    // A fixed number of steps, growing from 12 m to some 470 m: a ridge
    // farther than that casts no shadow here.
    for (uint i = 1; i <= 20; i++)
    {
        float t = 12.0 * float(i * i);
        float3 p = position + sun * t;
        if (p.y > 3500.0)
            break;
        float clearance = p.y - terrain_height(p.xz);
        visibility = min(visibility, saturate(clearance / (softness + 0.05 * t) + 0.5));
        if (visibility <= 0.0)
            break;
    }
    return visibility;
}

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
        // The land's shadow, once per slice (at its middle): marching the
        // heightmap is the costly part of this pass, and the volume is too
        // coarse to show the difference.
        float middle = 0.5 * (previous + t) * 1000.0;
        float land = haze_sun_visibility(camera + direction * middle, 15.0 + 0.02 * middle);
        for (int s = 0; s < STEPS; s++)
        {
            float3 position = origin + direction * (previous + (s + 0.5) * dt);
            float radius = max(length(position), GROUND_RADIUS + 1e-3);
            float sun_mu = dot(position, sun_direction) / radius;
            Medium medium = sample_medium(radius);
            // Cloud shadows cut shafts into the haze ("god rays"), and the
            // land's shadows darken it.
            float meters = (previous + (s + 0.5) * dt) * 1000.0;
            float3 world = camera + direction * meters;
            float shade = cloud_shadow(world) * land;
            float3 sunlight = sun_transmittance(radius, sun_mu) * shade;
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
