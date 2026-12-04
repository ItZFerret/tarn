// Light under water.
//
// Where the water is (the sea at rest, and the rivers and lakes from the
// landscape's water-level texture), how much sunlight reaches a point under
// it and in what pattern (caustics: the waves focus sunlight into a shifting
// net of bright lines on the bed), and the water's color, which tints
// whatever is seen through it from below.
//
// The caustics are procedural rather than traced: two layers of cell edges
// drift past each other, warped so the cells are not visibly polygons, and
// are normalized so the pattern only moves light around without adding any.
// Their contrast grows with the depth of water above (a few centimeters do
// not focus anything) and fades again in deep water, where the lines blur
// together.
#ifndef TARN_WATER_UNDERWATER_HLSL
#define TARN_WATER_UNDERWATER_HLSL

#include "core/frame.hlsl"

static const float WATER_IOR = 1.333;
// Below every ground: what water_level() returns where there is no water.
static const float NO_WATER_LEVEL = -1.0e4;

// Elevation of the water surface over `xz` (meters), or NO_WATER_LEVEL.
// `fresh` says whether it is a river or lake rather than the sea.
float water_level(float2 xz, out bool fresh)
{
    fresh = false;
    float level = g_frame.ocean.y > 0.5 ? g_frame.ocean.x : NO_WATER_LEVEL;
    bool on_landscape = g_frame.terrain_extent.w > 0.0 && max(abs(xz.x), abs(xz.y)) < g_frame.terrain_extent.x;
    if (g_frame.inland_water_level != INVALID_INDEX && on_landscape)
    {
        Texture2D<float> levels = ResourceDescriptorHeap[g_frame.inland_water_level];
        float inland = levels.SampleLevel(g_linear_clamp, xz * g_frame.terrain_extent.y + 0.5, 0.0);
        if (inland > level)
        {
            level = inland;
            fresh = true;
        }
    }
    return level;
}

// Light absorbed per meter. Fresh water is clearer than the sea and a little
// greener; the factors mirror `Ocean::render` in crates/tarn_render/src/ocean.rs.
float3 water_absorption(bool fresh)
{
    return g_frame.water_absorption.rgb * (fresh ? float3(0.7, 0.9, 1.3) : 1.0);
}

// Fraction of the light coming down that deep water scatters back.
float3 water_scatter(bool fresh)
{
    return g_frame.water_scatter.rgb * (fresh ? float3(1.0, 0.9, 0.55) : 1.0);
}

// How deep under water the camera is (meters; zero or less above it).
float camera_submersion(out bool fresh)
{
    float3 camera = g_frame.camera_position.xyz;
    return water_level(camera.xz, fresh) - camera.y;
}

// The edges of a field of cells around drifting points: zero on an edge,
// growing toward each cell's middle (the second-nearest point's distance
// minus the nearest's).
float cell_edges(float2 p, float time)
{
    float2 cell = floor(p);
    float2 f = p - cell;
    float nearest = 8.0;
    float second = 8.0;
    for (int j = -1; j <= 1; j++)
    {
        for (int i = -1; i <= 1; i++)
        {
            uint h = hash2(int2(cell) + int2(i, j));
            float2 seed = float2(hash_to_float(h), hash_to_float(pcg(h + 1u)));
            // Each point circles slowly about its spot in the cell.
            float2 point_at = 0.5 + 0.4 * sin(time * (0.6 + 0.5 * seed.yx) + TAU * seed);
            float d = length(float2(i, j) + point_at - f);
            if (d < nearest)
            {
                second = nearest;
                nearest = d;
            }
            else
            {
                second = min(second, d);
            }
        }
    }
    return second - nearest;
}

// Bright lines along cell edges, `width` wide, with an average of one.
float caustic_lines(float2 p, float width, float time)
{
    // The mean of exp(-edge / width) over the plane, measured.
    float mean = 1.0 - exp(-2.2 * width);
    return exp(-cell_edges(p, time) / width) / mean;
}

// The caustic pattern on `position`, `depth` meters under the water, for
// the sun shining down along `refracted` (pointing down into the water).
// Averages one.
float caustics(float3 position, float depth, float3 refracted)
{
    float2 xz = position.xz;
    // Follow the light back up to where it entered the surface: that is the
    // patch of waves that focused it.
    float2 entry = xz - refracted.xz / min(refracted.y, -0.2) * depth;
    float time = g_frame.time;
    // The lines are about as far apart as the short waves that make them
    // are long; a slow warp breaks up the cells' straight sides.
    float2 p = entry / 1.4;
    p += float2(value_noise(p * 0.6 + time * 0.12), value_noise(p * 0.6 + 17.3 - time * 0.1)) * 0.9;
    // Deeper water blurs the lines. So does distance: lines thinner than a
    // pixel would only flicker, so they are widened to a pixel or two (in
    // the pattern's units, where cells are about one across).
    float width = lerp(0.05, 0.3, saturate(depth / 8.0));
    float pixel = distance(position, g_frame.camera_position.xyz) * 2.0 / (g_frame.proj[1][1] * g_frame.render_size.y) / 1.4;
    width = max(width, pixel * 2.5);
    float pattern = 0.5 * (caustic_lines(p, width, time * 0.9) + caustic_lines(p * 1.37 + 5.1, width * 1.2, time * 1.15));
    // How strongly the waves focus: hardly at all in a film of water, most
    // at a meter or two, less again in deep water and on a calm day.
    float wind = length(g_frame.wind.xy);
    float contrast = smoothstep(0.03, 0.5, depth) * exp(-depth / 16.0) * lerp(0.6, 0.85, saturate(wind / 6.0));
    return lerp(1.0, pattern, contrast);
}

// Sunlight reaching `position` relative to what it would be with no water:
// the light bent at the surface, dimmed by the water it crossed and
// focused into caustics. One above the water.
float3 underwater_sunlight(float3 position)
{
    bool fresh;
    float depth = water_level(position.xz, fresh) - position.y;
    if (depth <= 0.0)
        return 1.0;
    float3 sun = g_frame.sun_direction.xyz;
    float3 refracted = refract(-sun, float3(0.0, 1.0, 0.0), 1.0 / WATER_IOR);
    if (all(refracted == 0.0))
        return 0.0;
    float path = depth / max(-refracted.y, 0.05);
    // (Fresnel reflection at the surface, Schlick's estimate.)
    float entering = 1.0 - (0.02 + 0.98 * pow5(1.0 - saturate(sun.y)));
    // Moonlight makes caustics too, but they are too faint to notice.
    float focus = g_frame.celestial.w > 0.5 ? 1.0 : caustics(position, depth, refracted);
    return exp(-water_absorption(fresh) * path) * entering * focus;
}

// Skylight reaching `position` relative to what it would be with no water:
// dimmed by the water above. One above the water.
float3 underwater_skylight(float3 position)
{
    bool fresh;
    float depth = water_level(position.xz, fresh) - position.y;
    if (depth <= 0.0)
        return 1.0;
    // Skylight comes down at all angles; on average it crosses about one
    // and a half times the depth.
    return exp(-water_absorption(fresh) * depth * 1.5);
}

#endif
