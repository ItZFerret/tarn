// What the rest of the renderer asks the sky: how bright is it in a
// direction, how much sunlight reaches a point, and how much haze lies
// between the camera and a surface. Every integrator goes through these
// functions, so the sky model lives in one place. (The clouds themselves are
// in clouds/clouds.hlsl; this file only looks up what they already rendered.)
#ifndef TARN_SKY_SKY_HLSL
#define TARN_SKY_SKY_HLSL

#include "sky/atmosphere.hlsl"

static const float2 CLOUD_ENVIRONMENT_SIZE = float2(512.0, 192.0);
static const float CLOUD_SHADOW_SIZE = 1024.0;

// Radiance (nits) of the clear sky in `direction`: no clouds, no sun disc.
float3 atmosphere_radiance(float3 direction)
{
    Texture2D<float4> lut = ResourceDescriptorHeap[g_frame.sky_view_lut];
    float radius = atmosphere_radius(g_frame.camera_position.xyz);
    return lut.SampleLevel(g_linear_wrap, sky_view_lut_uv(direction, radius), 0.0).rgb;
}

// The cloud panorama covers directions from the horizon (v = 1) to straight
// up (v = 0), with extra resolution near the horizon.
float2 cloud_environment_uv(float3 direction)
{
    float u = atan2(direction.z, direction.x) / TAU + 0.5;
    float v = 1.0 - sqrt(saturate(asin(saturate(direction.y)) / (0.5 * PI)));
    return float2(u, v);
}

float3 cloud_environment_direction(float2 uv)
{
    float elevation = (1.0 - uv.y) * (1.0 - uv.y) * 0.5 * PI;
    float azimuth = (uv.x - 0.5) * TAU;
    return float3(cos(elevation) * cos(azimuth), sin(elevation), cos(elevation) * sin(azimuth));
}

// Radiance (nits) arriving from `direction`, with clouds, excluding the
// sun's disc. This is what rays that leave the scene see.
float3 sky_radiance(float3 direction)
{
    float3 radiance = atmosphere_radiance(direction);
    if (g_frame.cloud_layer.z > 0.0 && direction.y > 0.0)
    {
        Texture2D<float4> clouds = ResourceDescriptorHeap[g_frame.cloud_environment];
        float2 uv = cloud_environment_uv(direction);
        uv.y = clamp(uv.y, 0.5 / CLOUD_ENVIRONMENT_SIZE.y, 1.0 - 0.5 / CLOUD_ENVIRONMENT_SIZE.y);
        float4 cloud = clouds.SampleLevel(g_linear_wrap, uv, 0.0);
        radiance = radiance * cloud.a + cloud.rgb;
    }
    return radiance;
}

// Fraction of sunlight that gets through the clouds to `position`.
float cloud_shadow(float3 position)
{
    float3 sun = g_frame.sun_direction.xyz;
    if (g_frame.cloud_layer.z <= 0.0 || position.y >= g_frame.cloud_layer.y)
        return 1.0;
    // Follow the sunbeam up to the bottom of the cloud layer and look up
    // what is above that spot.
    float climb = max(g_frame.cloud_layer.x - position.y, 0.0) / max(sun.y, 0.05);
    float2 xz = position.xz + sun.xz * climb;
    float2 uv = (xz - g_frame.cloud_shadow.xy) * g_frame.cloud_shadow.z + 0.5;
    Texture2D<float> map = ResourceDescriptorHeap[g_frame.cloud_shadow_map];
    float shadow = map.SampleLevel(g_linear_clamp, uv, 0.0);
    // Beyond the map, and when the sun is too low for the lookup to mean
    // much, fall back to the layer's average.
    float2 edge = saturate((0.5 - abs(uv - 0.5)) * 10.0);
    float trust = edge.x * edge.y * smoothstep(0.03, 0.12, sun.y);
    return lerp(g_frame.cloud_shadow.w, shadow, trust);
}

// Illuminance (lux) of sunlight on a surface facing the sun at `position`:
// the sun above the atmosphere, dimmed and reddened by the air it crossed
// and by any clouds in the way. Shadows cast by geometry are not included.
float3 sun_illuminance(float3 position)
{
    float3 transmittance = sun_transmittance(atmosphere_radius(position), g_frame.sun_direction.y);
    return g_frame.sun_illuminance.rgb * transmittance * cloud_shadow(position);
}

// Radiance of the sun's disc itself, for rays that look straight at it.
float3 sun_disc_radiance(float3 direction)
{
    float cos_radius = g_frame.sun_direction.w;
    float cos_angle = dot(direction, g_frame.sun_direction.xyz);
    if (cos_angle < cos_radius)
        return 0.0;
    float radius = atmosphere_radius(g_frame.camera_position.xyz);
    if (ray_hits_ground(radius, direction.y))
        return 0.0;
    // Illuminance = radiance * solid angle of the disc.
    float solid_angle = TAU * (1.0 - cos_radius);
    float3 radiance = g_frame.sun_illuminance.rgb * transmittance_to_top(radius, direction.y) / solid_angle;
    // The sun's edge is dimmer than its center ("limb darkening").
    float center = sqrt(saturate((cos_angle - cos_radius) / (1.0 - cos_radius)));
    return radiance * (0.4 + 0.6 * center) / 0.8;
}

// The clouds between the camera and a surface `surface_distance` meters away
// at screen position `uv`: rgb = their light, a = how much of what is behind
// them shows through. `clouds` and `cloud_distance` are the screen-space
// cloud textures (see clouds/march.hlsl), or INVALID_INDEX without clouds.
float4 clouds_in_front(uint clouds, uint cloud_distance, float2 uv, float surface_distance)
{
    if (clouds == INVALID_INDEX)
        return float4(0.0, 0.0, 0.0, 1.0);
    Texture2D<float4> color_texture = ResourceDescriptorHeap[clouds];
    Texture2D<float> distance_texture = ResourceDescriptorHeap[cloud_distance];
    if (distance_texture.SampleLevel(g_linear_clamp, uv, 0.0) * 1000.0 > surface_distance)
        return float4(0.0, 0.0, 0.0, 1.0);
    return color_texture.SampleLevel(g_linear_clamp, uv, 0.0);
}

// Applies the haze between the camera and a surface `view_distance` meters
// away at screen position `uv`.
float3 apply_aerial_perspective(float3 radiance, float2 uv, float view_distance)
{
    Texture3D<float4> volume = ResourceDescriptorHeap[g_frame.aerial_volume];
    float w = sqrt(saturate(view_distance / g_frame.atmosphere.w));
    // Slice i holds the haze accumulated up to the far end of its interval,
    // w = (i + 1) / N, and its texel center is at (i + 0.5) / N.
    float half_texel = 0.5 / AERIAL_VOLUME_SIZE;
    float4 haze = volume.SampleLevel(g_linear_clamp, float3(uv, max(w - half_texel, half_texel)), 0.0);
    // Between the camera and the first slice, fade in from "no haze".
    haze = lerp(float4(0.0, 0.0, 0.0, 1.0), haze, saturate(w * AERIAL_VOLUME_SIZE));
    return radiance * haze.a + haze.rgb;
}

#endif
