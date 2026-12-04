// The light that water itself sends toward the eye: sunlight and skylight
// that came down into it and that it scatters back out of every meter.
// Used by the view from under water (water/underwater_view.hlsl) and by
// paths of the reference renderer that travel through water
// (reference/water_path.hlsl), so the two can be compared.
//
// It is a single-scattering estimate, not a simulation: the light at a
// point is what reaches its depth straight down from the surface, and the
// water scatters it mostly forward (it glows toward the sun).
#ifndef TARN_WATER_WATER_GLOW_HLSL
#define TARN_WATER_WATER_GLOW_HLSL

#include "water/underwater.hlsl"
#include "sky/sky.hlsl"

// Light the water scatters away per meter, on top of what it absorbs.
static const float WATER_EXTINCTION = 0.02;

// Light lost per meter of water: absorbed or scattered away.
float3 water_extinction(bool fresh)
{
    return water_absorption(fresh) + WATER_EXTINCTION;
}

// Radiance the water scatters toward a viewer looking along `direction`,
// at `depth` meters below the surface.
float3 water_glow(float depth, float3 direction, bool fresh)
{
    float3 absorption = water_absorption(fresh);
    float3 sun = g_frame.sun_direction.xyz;
    float3 refracted = refract(-sun, float3(0.0, 1.0, 0.0), 1.0 / WATER_IOR);
    float3 sunlight = 0.0;
    if (any(refracted != 0.0) && sun.y > 0.0)
    {
        float path = depth / max(-refracted.y, 0.05);
        sunlight = sun_illuminance(g_frame.camera_position.xyz) * sun.y * exp(-absorption * path);
        float toward_sun = saturate(dot(direction, -refracted));
        sunlight *= 0.45 + 3.0 * pow(toward_sun, 12.0);
    }
    float3 skylight = sky_irradiance() * exp(-absorption * depth * 1.5);
    return water_scatter(fresh) * (sunlight + skylight) * INV_PI;
}

#endif
