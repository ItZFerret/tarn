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

// Light from a lightning flash that fills the sky (nits): the clouds glow
// with it, and through them it lights the whole scene for an instant.
float3 lightning_radiance(float3 direction)
{
    float flash = g_frame.night_sky.w;
    if (flash <= 0.0)
        return 0.0;
    return flash * 2500.0 * float3(0.85, 0.9, 1.0) * saturate(direction.y * 0.8 + 0.3);
}

// The faint glow of a moonless night sky (nits): the upper atmosphere's
// airglow plus starlight scattered in the air, brighter toward the horizon,
// where the line of sight crosses more of the glowing layer. A few times the
// real value, so that a landscape under it is dark but not black.
float3 night_glow(float3 direction)
{
    return float3(0.5, 0.72, 1.0) * 6e-4 * (1.0 + 1.5 * (1.0 - saturate(direction.y + 0.05)));
}

// Radiance (nits) of the clear sky in `direction`: no clouds, no sun disc.
float3 atmosphere_radiance(float3 direction)
{
    Texture2D<float4> lut = ResourceDescriptorHeap[g_frame.sky_view_lut];
    float radius = atmosphere_radius(g_frame.camera_position.xyz);
    return lut.SampleLevel(g_linear_wrap, sky_view_lut_uv(direction, radius), 0.0).rgb
         + night_glow(direction) + lightning_radiance(direction);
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
// (At night the key light is the moon, whose disc is drawn by
// moon_disc_radiance() instead.)
float3 sun_disc_radiance(float3 direction)
{
    if (g_frame.celestial.w > 0.5)
        return 0.0;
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

// Radiance of the moon's disc: a sphere lit from one side by the sun,
// so it shows its phase, with darker "seas" (maria) on its face and a faint
// glow of light reflected from the earth on its night side.
float3 moon_disc_radiance(float3 direction)
{
    float3 to_moon = g_frame.moon_direction.xyz;
    float cos_radius = g_frame.moon_direction.w;
    float cos_angle = dot(direction, to_moon);
    if (cos_angle < cos_radius)
        return 0.0;
    float radius = atmosphere_radius(g_frame.camera_position.xyz);
    if (ray_hits_ground(radius, direction.y))
        return 0.0;
    float sin_radius = sqrt(max(1.0 - cos_radius * cos_radius, 1e-12));
    // Where on the disc this direction falls, from -1 to 1 across it, and
    // the surface normal of the moon's sphere there (facing the camera).
    float3 right = normalize(cross(float3(0.0, 1.0, 0.0), to_moon) + float3(1e-5, 0.0, 0.0));
    float3 up = cross(to_moon, right);
    float3 across = direction - to_moon * cos_angle;
    float2 disc = float2(dot(across, right), dot(across, up)) / sin_radius;
    float3 normal = disc.x * right + disc.y * up - to_moon * sqrt(saturate(1.0 - dot(disc, disc)));
    // The moon's dusty surface scatters light back almost evenly whatever
    // the angle (Lommel-Seeliger), which is why the full moon looks like a
    // flat disc instead of a shaded ball.
    float lit = saturate(dot(normal, g_frame.celestial.xyz));
    float seen = saturate(-dot(normal, to_moon));
    float brightness = 2.0 * lit / max(lit + seen, 1e-3);
    float maria = smoothstep(0.45, 0.7, value_fbm(disc * 2.2 + 5.0, 4));
    float albedo = lerp(1.0, 0.55, maria) * (0.9 + 0.2 * value_noise(disc * 14.0));
    float earthshine = 0.004;
    float edge = smoothstep(1.0, 0.92, length(disc));
    return g_frame.moon_radiance.rgb * (brightness * albedo + earthshine) * edge
         * transmittance_to_top(radius, direction.y);
}

// Stars and the Milky Way. They are always there; in daylight the sky is a
// hundred thousand times brighter and hides them.
float3 star_radiance(float3 direction)
{
    float brightness = g_frame.night_sky.x;
    if (brightness <= 0.0 || direction.y < -0.05)
        return 0.0;
    // Into the frame of the turning sky: z along the celestial pole (which
    // stands as high above the northern horizon as the latitude), rotated
    // by the time of day.
    float latitude = g_frame.night_sky.z;
    float3 pole = float3(0.0, sin(latitude), -cos(latitude));
    float3 east = float3(1.0, 0.0, 0.0);
    float3 meridian = cross(pole, east);
    float3 local = float3(dot(direction, east), dot(direction, meridian), dot(direction, pole));
    float s, c;
    sincos(g_frame.night_sky.y, s, c);
    local.xy = float2(c * local.x - s * local.y, s * local.x + c * local.y);

    // Each star is a point; spread it over about a pixel so it neither
    // vanishes between pixels nor aliases.
    float pixel_angle = 2.0 / (g_frame.proj[1][1] * g_frame.render_size.y);
    float sigma = pixel_angle * 0.65;
    static const float CELLS = 150.0;
    float3 p = local * CELLS;
    int3 base = int3(floor(p));
    float3 radiance = 0.0;
    for (int z = -1; z <= 1; z++)
    for (int y = -1; y <= 1; y++)
    for (int x = -1; x <= 1; x++)
    {
        int3 cell = base + int3(x, y, z);
        uint h = hash3(cell);
        if (hash_to_float(h) > 0.012)
            continue;
        uint h1 = pcg(h), h2 = pcg(h1), h3 = pcg(h2), h4 = pcg(h3);
        float3 star = normalize((float3(cell) + float3(hash_to_float(h1), hash_to_float(h2), hash_to_float(h3))) / CELLS);
        float3 offset = local - star;
        float angle2 = dot(offset, offset);
        if (angle2 > 16.0 * sigma * sigma)
            continue;
        // Magnitudes from about -1 (brightest) to 6.5 (faintest seen by eye),
        // with faint stars far more common; 2.1e-6 lux is magnitude 0.
        float r = hash_to_float(h4);
        float magnitude = 6.5 - 7.5 * r * r * r * r;
        float illuminance = 2.1e-6 * pow(10.0, -0.4 * magnitude);
        // A little twinkling.
        illuminance *= 1.0 + 0.25 * sin(g_frame.time * (3.0 + 4.0 * r) + float(h & 1023u));
        // Hot stars are blue-white, cool ones orange.
        float temperature = hash_to_float(pcg(h4));
        float3 color = lerp(float3(1.0, 0.78, 0.6), float3(0.75, 0.85, 1.0), temperature);
        radiance += color * illuminance / (TAU * sigma * sigma) * exp(-angle2 / (2.0 * sigma * sigma));
    }

    // The Milky Way: a faint, patchy band along the plane of the galaxy,
    // split by dark lanes of dust.
    static const float3 GALACTIC_POLE = float3(-0.867, -0.198, 0.456);
    float band = dot(local, GALACTIC_POLE);
    float glow = exp(-band * band / 0.03) * (0.35 + 0.65 * value_fbm(local.xy * 5.0 + local.z * 3.0, 4));
    float dust = 1.0 - 0.7 * exp(-band * band / 0.002) * smoothstep(0.3, 0.7, value_fbm(local.yz * 9.0, 3));
    radiance += float3(0.8, 0.85, 1.0) * 0.004 * glow * dust;

    float radius = atmosphere_radius(g_frame.camera_position.xyz);
    return radiance * brightness * transmittance_to_top(radius, max(direction.y, 0.0));
}

// Everything the camera sees in the sky beyond the air itself: the sun's
// disc, the moon and the stars.
float3 celestial_radiance(float3 direction)
{
    return sun_disc_radiance(direction) + moon_disc_radiance(direction) + star_radiance(direction);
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

// Light arriving on a horizontal surface from the whole sky (lux),
// estimated from a few directions.
float3 sky_irradiance()
{
    float3 sun = g_frame.sun_direction.xyz;
    float3 side = normalize(float3(sun.x, 0.0, sun.z) + float3(1e-4, 0.0, 0.0));
    float3 radiance = 0.4 * sky_radiance(float3(0.0, 1.0, 0.0));
    radiance += 0.3 * sky_radiance(normalize(side + float3(0.0, 0.7, 0.0)));
    radiance += 0.3 * sky_radiance(normalize(float3(0.0, 0.7, 0.0) - side));
    return radiance * PI;
}

#endif
