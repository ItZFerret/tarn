// Falling rain and snow.
//
// Drops and flakes are not geometry. For each pixel the view ray is
// intersected with a few cylinders around the camera; on each cylinder's
// surface a grid of cells scrolls downward (and sideways with the wind), and
// each cell may hold one drop. Rain is drawn as thin streaks lit by the sky
// (a falling drop is smeared out over the exposure), snow as soft flakes
// that sway as they fall. Anything behind the surface at that pixel is
// skipped, so precipitation stops at walls, trees and terrain.
//
// Runs at display resolution after upscaling, so streaks stay sharp. The
// Rust side is crates/tarn_render/src/weather.rs.
#include "sky/sky.hlsl"
#include "water/underwater.hlsl"

cbuffer Pass : register(b2)
{
    uint p_depth; // Texture2D<float>, the depth buffer at render resolution
    uint p_color; // RWTexture2D<float4>, exposed radiance at display resolution
    uint p_pad0;
    uint p_pad1;
};

static const uint LAYERS = 6;
static const float NEAREST_LAYER = 1.2; // meters
static const float LAYER_GROWTH = 1.75; // each layer this much farther out

struct Precipitation
{
    float cell_width;  // fraction of the layer's radius
    float cell_height; // fraction of the layer's radius
    float fall_speed;  // m/s
    float size;        // drop width or flake radius in meters
    float length;      // streak length in meters (rain)
    float sway;        // fraction of a cell (snow)
};

// Distance from p to the segment from a to b.
float segment_distance(float2 p, float2 a, float2 b)
{
    float2 ab = b - a;
    float t = saturate(dot(p - a, ab) / max(dot(ab, ab), 1e-8));
    return length(p - a - ab * t);
}

// Coverage (0..1) of the pixel by drops on one cylinder of `radius`.
// `pixel_size` is the width of a pixel in meters at that distance.
float layer_coverage(float3 direction, float radius, float pixel_size, Precipitation kind, float amount, float salt)
{
    float horizontal = length(direction.xz);
    if (horizontal < 1e-3)
        return 0.0;
    float t = radius / horizontal;
    float height = g_frame.camera_position.y + direction.y * t;

    // Around the cylinder in meters, wrapped so whole cells fit.
    float angle = atan2(direction.z, direction.x);
    float cell_w = kind.cell_width * radius;
    float cells_around = max(round(TAU * radius / cell_w), 3.0);
    cell_w = TAU * radius / cells_around;
    float u = (angle / TAU + 0.5) * cells_around * cell_w;

    // The wind blows the drops along the cylinder by its tangential part.
    float2 tangent = float2(-direction.z, direction.x) / horizontal;
    float slant = dot(g_frame.wind.xy, tangent) / kind.fall_speed;
    float cell_h = kind.cell_height * radius;
    float fallen = height + kind.fall_speed * g_frame.time;
    u -= slant * fallen;
    float2 cell = floor(float2(u / cell_w, fallen / cell_h));

    float coverage = 0.0;
    // A drop near the top or bottom of its cell can reach into the next.
    for (int dy = -1; dy <= 1; dy++)
    {
        float2 c = cell + float2(0.0, dy);
        float2 wrapped = float2(fmod(fmod(c.x, cells_around) + cells_around, cells_around), c.y);
        uint h = hash3(int3(wrapped, int(salt)));
        if (hash_to_float(h) > amount)
            continue;
        float2 center = (c + float2(0.15 + 0.7 * hash_to_float(pcg(h)), hash_to_float(pcg(h + 7u)))) * float2(cell_w, cell_h);
        float2 here = float2(u, fallen);
        float d;
        float width;
        if (kind.length > 0.0)
        {
            // A streak along the direction of fall.
            float2 along = normalize(float2(slant, 1.0)) * kind.length * 0.5;
            d = segment_distance(here, center - along, center + along);
            width = kind.size;
        }
        else
        {
            float phase = hash_to_float(pcg(h + 13u)) * TAU;
            center.x += sin(g_frame.time * 1.7 + phase) * kind.sway * cell_w;
            d = length(here - center);
            width = kind.size * (0.6 + 0.8 * hash_to_float(pcg(h + 21u)));
        }
        // Thinner than a pixel: draw a pixel wide, but fainter.
        float drawn = max(width, pixel_size);
        coverage += saturate(1.0 - d / drawn) * (width / drawn);
    }
    return saturate(coverage);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= uint2(g_frame.display_size.xy)))
        return;
    float rain = g_frame.weather.x;
    float snow = g_frame.weather.y;
    bool fresh;
    if (rain + snow <= 0.001 || camera_submersion(fresh) > 0.0)
        return;
    Texture2D<float> depth_texture = ResourceDescriptorHeap[p_depth];
    RWTexture2D<float4> color = ResourceDescriptorHeap[p_color];

    float2 uv = (pixel + 0.5) * g_frame.display_size.zw;
    uint2 render_pixel = min(uint2(uv * g_frame.render_size.xy), uint2(g_frame.render_size.xy) - 1);
    float depth = depth_texture[render_pixel];
    float3 origin = g_frame.camera_position.xyz;
    float3 point_on_ray = world_from_depth(uv, depth > 0.0 ? depth : 0.5);
    float3 direction = normalize(point_on_ray - origin);
    float surface = depth > 0.0 ? distance(origin, point_on_ray) : 1e9;
    float pixel_angle = 2.0 / (g_frame.proj[1][1] * g_frame.display_size.y);

    // Light on a drop or a flake: the sky all around, plus the sun on flakes.
    float3 sky = sky_radiance(float3(0.0, 1.0, 0.0));
    float3 sun = sun_illuminance(origin) * max(g_frame.sun_direction.y, 0.0);

    Precipitation drops = { 0.11, 0.9, 9.0, 0.0012, 0.55, 0.0 };
    Precipitation flakes = { 0.1, 0.1, 1.1, 0.009, 0.0, 0.35 };
    float3 drop_radiance = sky * 1.1 + lightning_radiance(float3(0.0, 1.0, 0.0)) * 0.2;
    float3 flake_radiance = (sky * PI * 0.8 + sun * 0.5) * 0.85 / PI;

    float rain_cover = 0.0;
    float snow_cover = 0.0;
    float radius = NEAREST_LAYER;
    for (uint layer = 0; layer < LAYERS; layer++)
    {
        float t = radius / max(length(direction.xz), 1e-3);
        if (t < surface)
        {
            float pixel_size = t * pixel_angle;
            // Far layers fade: their drops are lost in the haze.
            float fade = 1.0 - layer / float(LAYERS) * 0.5;
            if (rain > 0.0)
                rain_cover += layer_coverage(direction, radius, pixel_size, drops, rain, layer) * fade * (1.0 - rain_cover);
            if (snow > 0.0)
                snow_cover += layer_coverage(direction, radius, pixel_size, flakes, snow, layer + 17) * fade * (1.0 - snow_cover);
        }
        radius *= LAYER_GROWTH;
    }

    float3 before = color[pixel].rgb;
    // Rain drops are mostly transparent: they bend the scene more than they
    // hide it.
    float3 after = lerp(before, expose(drop_radiance), rain_cover * 0.35);
    after = lerp(after, expose(flake_radiance), snow_cover * 0.9);
    color[pixel] = float4(after, color[pixel].a);
}
