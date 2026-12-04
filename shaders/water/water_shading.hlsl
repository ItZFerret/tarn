// How water looks, given a point on its surface. Shared by the ocean and by
// rivers and lakes.
//
// Water is drawn after everything solid, on top of the finished image of
// what lies beneath it. Each pixel combines:
//
//   reflection   a ray traced in the mirror direction: sky, clouds, terrain
//   refraction   the image behind the water, bent by the surface's slope and
//                tinted by the depth of water it is seen through
//   scattering   the water's own color, from light that entered it and
//                bounced back out
//   sun glint    sunlight reflected off the ripples
//   foam         where crests break and where waves meet the shore
//
// How much is reflected versus refracted follows the Fresnel equations: water
// is nearly transparent looking straight down and a mirror at a glancing
// angle.
//
// From under the water (see shade_water_from_below()) the surface is a
// window onto the sky straight overhead and a mirror of the water itself
// everywhere else.
#ifndef TARN_WATER_SHADING_HLSL
#define TARN_WATER_SHADING_HLSL

#include "lighting/shade_hit.hlsl"

// Water reflects 2% of light that hits it head-on.
static const float WATER_F0 = 0.02;

// Mirrors `WaterScreen` in crates/tarn_render/src/ocean.rs.
struct WaterScreen
{
    uint opaque_color;   // Texture2D<float4>: the lit scene without water, exposed
    uint opaque_depth;   // Texture2D<float>: its depth buffer
    uint clouds;         // Texture2D<float4>: screen-space clouds, or INVALID_INDEX
    uint cloud_distance; // Texture2D<float>
    float4 absorption;   // rgb = fraction of light absorbed per meter (as an exponent), w unused
    float4 scatter;      // rgb = fraction of incoming light deep water sends back up, w unused
};

struct WaterPoint
{
    float3 position; // world position on the surface
    float3 normal;   // surface normal, pointing up out of the water
    float foam;      // 0..1 foam from breaking waves
    float variance;  // slope variance of ripples smaller than the pixel
    float height;    // how far above calm water this point is, in meters
    float view_depth; // distance from the camera along its view direction
    float2 rest;     // a position that follows the water, for texturing
    float surf;      // 0..1: how much foam waves leave where the water meets the land
};

// The average reflectance of a rippled water surface seen at an angle whose
// cosine is `n_dot_v`, when the ripples' slopes have standard deviation
// `sigma`. Ripples facing the viewer reflect less than a flat surface would
// at a glancing angle, which is why a rough sea does not mirror the horizon.
// (Fit from Bruneton et al., "Real-time Realistic Ocean Lighting", 2010.)
float water_reflectance(float n_dot_v, float sigma)
{
    float mean = pow(1.0 - n_dot_v, 5.0 * exp(-2.69 * sigma)) / (1.0 + 22.7 * pow(sigma, 1.5));
    return WATER_F0 + (1.0 - WATER_F0) * mean;
}

// What a mirror ray from the water sees.
//
// Nearby, that is everything: the trees on the bank stand on their heads in
// a lake. Farther off a single ray per pixel cannot resolve trees and rocks,
// only alias them into speckle, so past REFLECTION_DETAIL meters the ray sees
// the land alone, with forest drawn as a canopy and no shadows of trees.
static const float REFLECTION_DETAIL = 140.0;

float3 water_reflection(float3 origin, float3 direction, inout Rng rng)
{
    HitInfo hit = trace_ray(origin, direction, 0.0, REFLECTION_DETAIL);
    if (!hit.hit)
    {
        g_ray_mask = RAY_MASK_LAND;
        hit = trace_ray(origin, direction, REFLECTION_DETAIL, 1.0e6);
    }
    if (!hit.hit)
    {
        g_ray_mask = RAY_MASK_ALL;
        return sky_radiance(direction);
    }
    Surface surface = surface_from_hit(hit, direction, 2.0);
    float3 radiance = surface.emissive + shade_direct(surface, -direction, rng);
    radiance += surface.diffuse_albedo * ambient_light(surface.normal);
    g_ray_mask = RAY_MASK_ALL;
    // Distant shores fade into the haze, like they do when seen directly.
    float haze = 1.0 - exp(-hit.t * g_frame.atmosphere.y / 60000.0);
    return lerp(radiance, atmosphere_radiance(normalize(float3(direction.x, 0.02, direction.z))), haze);
}

// A cellular pattern that looks like foam bubbles, 0..1.
float foam_pattern(float2 position, float scale)
{
    Texture3D<float4> noise = ResourceDescriptorHeap[g_frame.cloud_base_noise];
    float3 p = float3(position * scale, g_frame.time * 0.03);
    float4 a = noise.SampleLevel(g_linear_wrap, p, 0.0);
    float4 b = noise.SampleLevel(g_linear_wrap, p * 3.1 + 0.37, 0.0);
    return saturate(a.g * 0.65 + b.b * 0.35);
}

// Radiance (nits) leaving the surface downward toward a camera under the
// water, before the water between them dims it (water/underwater_view.hlsl
// does that for every pixel).
float3 shade_water_from_below(WaterPoint water, WaterScreen screen, float3 view)
{
    // Seen from below the surface faces down.
    float3 normal = -water.normal;
    if (dot(normal, view) < 0.05)
        normal = normalize(normal + view * (0.05 - dot(normal, view)));
    float3 sun = g_frame.sun_direction.xyz;
    float3 sunlight = sun_illuminance(water.position) * max(sun.y, 0.0);
    float3 skylight = sky_irradiance();
    // The body of the water, lit from above: what the surface mirrors.
    float3 water_body = screen.scatter.rgb * (sunlight + skylight) * INV_PI;

    // Light from above leaves the water only within about 49 degrees of
    // straight up (Snell's window); beyond that the surface reflects
    // everything back down.
    float3 out_of_water = refract(-view, normal, WATER_IOR);
    if (all(out_of_water == 0.0))
        return water_body;
    float cos_out = saturate(dot(out_of_water, -normal));
    float fresnel = WATER_F0 + (1.0 - WATER_F0) * pow5(1.0 - cos_out);
    float3 sky = atmosphere_radiance(out_of_water);
    // The sun through the ripples: a soft spot rather than a sharp disc.
    float spread = 0.004 + water.variance;
    float to_sun = dot(out_of_water, sun);
    sky += sun_illuminance(water.position) * exp((to_sun - 1.0) / spread) / (TAU * spread);
    // Radiance squeezed into the denser water grows by the square of its
    // refractive index.
    float3 window = sky * (WATER_IOR * WATER_IOR);
    return lerp(window, water_body, fresnel);
}

// How much the interactive ripples (water/ripples.hlsl) tilt the water at
// world `xz`, as the change in the normal's x and z. Zero outside their
// window.
float2 water_ripple_slope(float2 xz)
{
    if (g_frame.ripple_heights == INVALID_INDEX)
        return 0.0;
    float4 window = g_frame.ripple_window;
    float2 uv = (xz - window.xy) / window.z;
    if (any(uv <= 0.0) || any(uv >= 1.0))
        return 0.0;
    Texture2D<float> heights = ResourceDescriptorHeap[g_frame.ripple_heights];
    float texel = 1.0 / window.w;
    float cell = window.z / window.w;
    float left = heights.SampleLevel(g_linear_clamp, uv - float2(texel, 0.0), 0.0);
    float right = heights.SampleLevel(g_linear_clamp, uv + float2(texel, 0.0), 0.0);
    float down = heights.SampleLevel(g_linear_clamp, uv - float2(0.0, texel), 0.0);
    float up = heights.SampleLevel(g_linear_clamp, uv + float2(0.0, texel), 0.0);
    // The normal of a height field h is (-dh/dx, 1, -dh/dz).
    return -float2(right - left, up - down) / (2.0 * cell);
}

// Radiance (nits) leaving the water toward the camera at `pixel`.
float3 shade_water(WaterPoint water, WaterScreen screen, float2 pixel)
{
    bool fresh;
    if (camera_submersion(fresh) > 0.0)
        return shade_water_from_below(water, screen, normalize(g_frame.camera_position.xyz - water.position));

    Texture2D<float4> opaque_color = ResourceDescriptorHeap[screen.opaque_color];
    Texture2D<float> opaque_depth = ResourceDescriptorHeap[screen.opaque_depth];

    float3 to_camera = g_frame.camera_position.xyz - water.position;
    float view_distance = length(to_camera);
    float3 view = to_camera / view_distance;
    float2 uv = pixel * g_frame.render_size.zw;
    Rng rng = rng_init(uint2(pixel), g_frame.frame_index);

    // Rain drops landing on the water ring it with ripples (fading out with
    // distance, where they are far smaller than a pixel).
    float3 normal = water.normal;
    float2 ripples = rain_ripples(water.position.xz) * saturate(1.0 - view_distance / 120.0);
    ripples += water_ripple_slope(water.position.xz);
    normal = normalize(normal + float3(ripples.x, 0.0, ripples.y));
    // A normal tilted away from the viewer would reflect what is under the
    // water; lean it back until it faces them.
    float n_dot_v = dot(normal, view);
    if (n_dot_v < 0.03)
    {
        normal = normalize(normal + view * (0.03 - n_dot_v));
        n_dot_v = max(dot(normal, view), 1e-3);
    }
    float sigma = sqrt(water.variance);
    float reflectance = water_reflectance(n_dot_v, sigma);

    // --- Light from above --------------------------------------------------
    float3 sun_direction = g_frame.sun_direction.xyz;
    float3 origin = offset_ray_origin(water.position, float3(0.0, 1.0, 0.0));
    float sun_visible = 0.0;
    if (sun_direction.y > 0.0)
        sun_visible = trace_visibility(origin, sun_direction, 0.0, 1.0e6) ? 1.0 : 0.0;
    float3 sunlight = sun_illuminance(water.position) * sun_visible;
    float3 skylight = sky_irradiance();

    // --- Reflection --------------------------------------------------------
    float3 mirror = reflect(-view, normal);
    // Unresolved ripples tilt toward the viewer on average, so a rough sea
    // reflects a patch of sky higher than the mirror direction.
    mirror.y = abs(mirror.y) + 0.35 * sigma;
    mirror = normalize(mirror);
    float3 reflected = water_reflection(origin, mirror, rng);

    // Sun glint: the ripples act as a rough mirror for the sun.
    Surface glint;
    glint.position = water.position;
    glint.normal = normal;
    glint.geometric_normal = normal;
    glint.diffuse_albedo = 0.0;
    glint.f0 = WATER_F0;
    // Slope variance is the square of the GGX width; roughness is its root.
    glint.roughness = sqrt(clamp(sqrt(water.variance), 0.01, 0.6));
    glint.emissive = 0.0;
    glint.opacity = 1.0;
    float3 sun_glint = evaluate_brdf(glint, view, sun_direction).specular * sunlight;

    // --- What is under the water -------------------------------------------
    // Bend the line of sight by the surface slope: look up the scene a little
    // to the side, more so in deeper water.
    float depth_here = opaque_depth[uint2(pixel)];
    float thickness = depth_here > 0.0 ? (linear_depth(depth_here) - water.view_depth) * view_distance / water.view_depth : 1.0e4;
    float3 bend = mul((float3x3)g_frame.view, float3(normal.x, 0.0, normal.z));
    float2 offset = bend.xy * float2(g_frame.proj[0][0], -g_frame.proj[1][1]) * (0.12 * min(thickness, 4.0) / water.view_depth);
    float2 refracted_uv = uv + offset;
    float depth_there = opaque_depth.SampleLevel(g_point_clamp, refracted_uv, 0.0);
    // The bent ray must still end under the water, not on something in
    // front of it.
    bool submerged = depth_there <= 0.0 || linear_depth(depth_there) > water.view_depth;
    if (!submerged || any(refracted_uv < 0.0) || any(refracted_uv > 1.0))
    {
        refracted_uv = uv;
        depth_there = depth_here;
    }
    float path = depth_there > 0.0 ? max(linear_depth(depth_there) - water.view_depth, 0.0) * view_distance / water.view_depth : 1.0e4;
    float3 behind = depth_there > 0.0 ? unexpose(opaque_color.SampleLevel(g_linear_clamp, refracted_uv, 0.0).rgb) : 0.0;

    // What lies under the water was lit through it already (see
    // water/underwater.hlsl); here the light is absorbed again on its way
    // back up to the eye.
    float3 transmittance = exp(-screen.absorption.rgb * path);
    float3 downwelling = sunlight * max(sun_direction.y, 0.0) * (1.0 - WATER_F0) + skylight;
    float3 scattered = screen.scatter.rgb * downwelling * INV_PI;
    // Sunlight shining through the thin top of a wave toward the viewer
    // lights it up from inside.
    float through = pow(saturate(dot(-view, sun_direction) * 0.5 + 0.5), 4.0);
    float crest = saturate(water.height * 0.6 + 0.15) * saturate(1.0 - n_dot_v);
    scattered += screen.scatter.rgb * sunlight * (2.5 * through * crest * INV_PI);
    float3 below = behind * transmittance + scattered * (1.0 - transmittance);

    float3 radiance = lerp(below, reflected, reflectance) + sun_glint;

    // --- Foam --------------------------------------------------------------
    float water_depth = path * abs(view.y);
    float shore = 1.0 - smoothstep(0.0, 0.45, water_depth);
    // Shore foam pulses as waves wash in.
    shore *= (0.5 + 0.5 * sin(water_depth * 14.0 - g_frame.time * 1.7)) * water.surf;
    // Foam is clumps of bubbles a few meters across with a finer lace of
    // holes in them. The lace is too fine to show from far away.
    float clumps = foam_pattern(water.rest, 0.11);
    float lace = foam_pattern(water.rest + 17.0, 0.53);
    float pattern = lerp(clumps, 0.45 * clumps + 0.55 * lace, exp(-view_distance / 120.0));
    float coverage = saturate(water.foam + shore * 0.8);
    // Fading foam breaks up into the lace rather than dimming evenly, and
    // only the thick of it is solid white.
    float foam = smoothstep(0.0, 1.0, saturate((coverage - (1.0 - pattern) * 0.85) * 2.2)) * 0.92;
    float3 foam_light = sunlight * max(dot(normal, sun_direction), 0.0) + skylight;
    radiance = lerp(radiance, 0.8 * foam_light * INV_PI, foam);

    radiance = apply_aerial_perspective(radiance, uv, view_distance);
    float4 clouds = clouds_in_front(screen.clouds, screen.cloud_distance, uv, view_distance);
    radiance = radiance * clouds.a + clouds.rgb;

    // The last few centimeters of water at the shore are a clear film.
    float film = smoothstep(0.0, 0.04, depth_here > 0.0 ? thickness * abs(view.y) : 1.0);
    return lerp(unexpose(opaque_color[uint2(pixel)].rgb), radiance, film);
}

#endif
