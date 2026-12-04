// Ground fog and the light shafts in it.
//
// Fog lies in a layer whose density falls off with height (frame `fog`:
// density at the base, base altitude, thickness). For every pixel this pass
// marches from the camera to the surface (or 3 km into the sky), adding the
// sunlight and skylight the fog scatters toward the camera and dimming what
// is behind. Sunlight at each step is shadowed by a ray traced toward the
// sun, so trees, ridges and clouds cast shafts through the fog. The steps
// start at a different random offset every pixel and frame; FSR's temporal
// accumulation averages the noise away.
//
// Runs on the exposed scene color at render resolution, after lighting and
// water, before upscaling. The Rust side is crates/tarn_render/src/weather.rs.
#include "core/raytracing.hlsl"
#include "sky/sky.hlsl"
#include "water/underwater.hlsl"

cbuffer Pass : register(b2)
{
    uint p_depth; // Texture2D<float>, the depth buffer
    uint p_color; // RWTexture2D<float4>, exposed scene radiance
    uint p_steps; // samples along each ray
    uint p_shadows; // 1 = trace shadow rays for light shafts
};

static const float FOG_MAX_DISTANCE = 3000.0;

// Fog extinction (1/m) at altitude `y`. Fog droplets scatter nearly all the
// light they intercept, so this is also the scattering coefficient.
float fog_density(float y)
{
    return g_frame.fog.x * exp(-max(y - g_frame.fog.y, 0.0) / g_frame.fog.z);
}

float henyey_greenstein_phase(float cos_angle, float g)
{
    float g2 = g * g;
    return (1.0 - g2) / (4.0 * PI * pow(max(1.0 + g2 - 2.0 * g * cos_angle, 1e-4), 1.5));
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= uint2(g_frame.render_size.xy)))
        return;
    // Under water the water itself is the fog (water/underwater_view.hlsl).
    bool fresh;
    if (camera_submersion(fresh) > 0.0)
        return;
    Texture2D<float> depth_texture = ResourceDescriptorHeap[p_depth];
    RWTexture2D<float4> color = ResourceDescriptorHeap[p_color];

    float2 uv = (pixel + 0.5) * g_frame.render_size.zw;
    float depth = depth_texture[pixel];
    float3 origin = g_frame.camera_position.xyz;
    float3 far_point = world_from_depth(uv, depth > 0.0 ? depth : 0.5);
    float3 direction = normalize(far_point - origin);
    float end = depth > 0.0 ? min(distance(origin, far_point), FOG_MAX_DISTANCE) : FOG_MAX_DISTANCE;

    // Skylight comes from every direction; the zenith of the (cloudy) sky
    // stands in for the average. Sunlight has a forward-peaked phase.
    // (Fog scatters light many times over, which keeps it bright: count
    // the skylight in full.)
    float3 ambient = sky_radiance(float3(0.0, 1.0, 0.0));
    float3 to_sun = g_frame.sun_direction.xyz;
    float cos_sun = dot(direction, to_sun);
    float phase = lerp(henyey_greenstein_phase(cos_sun, 0.65), henyey_greenstein_phase(cos_sun, -0.2), 0.3);

    // Interleaved gradient noise, shifted every frame.
    float jitter = frac(52.9829189 * frac(dot(float2(pixel) + 5.588238 * float(g_frame.frame_index & 63u), float2(0.06711056, 0.00583715))));

    float3 scattered = 0.0;
    float transmittance = 1.0;
    float previous = 0.0;
    uint steps = max(p_steps, 1u);
    for (uint i = 0; i < steps; i++)
    {
        // Steps bunch up near the camera, where detail is largest on screen.
        float f = (i + jitter) / steps;
        float t = end * f * f;
        float dt = t - previous;
        previous = t;
        float3 p = origin + direction * t;
        float density = fog_density(p.y);
        if (density < 1e-7)
            continue;
        float3 sun = sun_illuminance(p);
        if (p_shadows != 0 && any(sun > 0.0) && to_sun.y > -0.05)
            sun *= trace_visibility(p, to_sun, 0.05, 4000.0) ? 1.0 : 0.0;
        float3 light = sun * phase + ambient;
        // Exact integral over the step for constant density.
        float step_transmittance = exp(-density * dt);
        scattered += transmittance * light * (1.0 - step_transmittance);
        transmittance *= step_transmittance;
    }
    // The rest of the way to the surface.
    float rest = max(end - previous, 0.0);
    float3 last = origin + direction * (previous + rest * 0.5);
    float rest_transmittance = exp(-fog_density(last.y) * rest);
    scattered += transmittance * ambient * (1.0 - rest_transmittance);
    transmittance *= rest_transmittance;

    float4 before = color[pixel];
    color[pixel] = float4(before.rgb * transmittance + expose(scattered), before.a);
}
