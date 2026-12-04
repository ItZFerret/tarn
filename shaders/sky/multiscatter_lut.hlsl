// Fills the multiple-scattering table: how much light arrives at a point
// after bouncing around the atmosphere two or more times.
//
// Following Hillaire, the second bounce is integrated exactly over the
// sphere of directions and all later bounces are approximated as a
// geometric series of the same fraction, which turns out to be very close
// to the truth because light that has scattered twice has lost almost all
// directionality.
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
    float2 uv = saturate((id.xy + 0.5 - 0.5) / (MULTISCATTER_LUT_SIZE - 1.0));
    float sun_mu = uv.x * 2.0 - 1.0;
    float radius = lerp(GROUND_RADIUS + 1e-3, ATMOSPHERE_RADIUS - 1e-3, uv.y);
    float3 origin = float3(0.0, radius, 0.0);
    float3 sun_direction = float3(sqrt(saturate(1.0 - sun_mu * sun_mu)), sun_mu, 0.0);

    const int DIRECTIONS = 8; // squared
    const int STEPS = 20;
    float3 second_order = 0.0;   // light after exactly two bounces
    float3 transfer = 0.0;       // fraction of light passed on to the next bounce
    for (int i = 0; i < DIRECTIONS * DIRECTIONS; i++)
    {
        float2 u = (float2(i % DIRECTIONS, i / DIRECTIONS) + 0.5) / DIRECTIONS;
        float cos_theta = 1.0 - 2.0 * u.x;
        float sin_theta = sqrt(saturate(1.0 - cos_theta * cos_theta));
        float phi = TAU * u.y;
        float3 direction = float3(sin_theta * cos(phi), cos_theta, sin_theta * sin(phi));

        float mu = direction.y;
        bool hits_ground = ray_hits_ground(radius, mu);
        float distance = distance_to_boundary(radius, mu);
        float dt = distance / STEPS;
        float3 throughput = 1.0;
        float3 radiance = 0.0;
        float3 factor = 0.0;
        for (int s = 0; s < STEPS; s++)
        {
            float3 position = origin + direction * ((s + 0.5) * dt);
            float sample_radius = length(position);
            float sample_sun_mu = dot(position, sun_direction) / sample_radius;
            Medium medium = sample_medium(sample_radius);
            float3 step_transmittance = exp(-medium.extinction * dt);

            // Sunlight scattered once, with a uniform phase function.
            float3 scattered = sun_transmittance(sample_radius, sample_sun_mu) * medium.scattering / (4.0 * PI);
            radiance += throughput * (scattered - scattered * step_transmittance) / max(medium.extinction, 1e-9);
            factor += throughput * (medium.scattering - medium.scattering * step_transmittance) / max(medium.extinction, 1e-9);
            throughput *= step_transmittance;
        }
        if (hits_ground)
        {
            // Sunlight bounced off the ground.
            float3 position = origin + direction * distance;
            float3 normal = normalize(position);
            float ground_sun_mu = dot(normal, sun_direction);
            radiance += throughput * sun_transmittance(GROUND_RADIUS, ground_sun_mu) * saturate(ground_sun_mu) * GROUND_ALBEDO / PI;
        }
        second_order += radiance;
        transfer += factor;
    }
    second_order /= DIRECTIONS * DIRECTIONS;
    transfer /= DIRECTIONS * DIRECTIONS;

    // second + second * transfer + second * transfer^2 + ...
    output[id.xy] = float4(second_order / (1.0 - transfer), 1.0);
}
