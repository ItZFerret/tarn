// What season and weather do to surfaces: snow lying above the snow line,
// rain darkening and wetting things, puddles with drops landing in them, and
// leaves and grass changing color through the year. The landscape
// (terrain/terrain_material.hlsl) and ordinary materials (core/material.hlsl)
// both call these, driven by the frame's `season` and `weather` fields, which
// crates/tarn_scene/src/climate.rs fills.
#ifndef TARN_CORE_CLIMATE_HLSL
#define TARN_CORE_CLIMATE_HLSL

#include "core/frame.hlsl"
#include "core/math.hlsl"
#include "core/scene.hlsl"

// Fresh snow: bright, slightly blue in its shadows, rough.
static const float3 SNOW_ALBEDO = float3(0.86, 0.89, 0.93);
static const float SNOW_ROUGHNESS = 0.62;

// How much of a surface snow covers, 0..1. `altitude` is meters above sea
// level, `up` the y of the surface normal and `breakup` a noise value in 0..1
// that makes the edge of the snow ragged instead of a contour line.
float snow_cover(float altitude, float up, float breakup)
{
    float depth = g_frame.season.z;
    if (depth <= 0.0)
        return 0.0;
    float snow_line = g_frame.season.w;
    float above = smoothstep(snow_line - 40.0, snow_line + 140.0, altitude + (breakup - 0.5) * 170.0);
    // Deep snow sticks to steeper slopes than a dusting does.
    float limit = lerp(0.2, 0.42, depth * above);
    float sticks = 1.0 - smoothstep(limit - 0.12, limit, 1.0 - up);
    // A thin fall lies in patches, at least near the snow line: higher up
    // it has lain longer and deeper.
    float deepening = max(altitude - snow_line, 0.0) / 250.0;
    float patches = smoothstep(0.0, 0.55, depth + deepening + (breakup - 0.5) * 0.5);
    return saturate(above * sticks * patches);
}

// Rain soaks into porous surfaces, which darkens them, and leaves a film of
// water on top that makes them shinier. `porosity` is 0 for metal or glass
// and 1 for soil.
void wet_surface(inout float3 albedo, inout float roughness, float porosity, float wetness)
{
    if (wetness <= 0.0)
        return;
    albedo *= lerp(1.0, lerp(0.82, 0.5, porosity), wetness);
    // Water fills the pores of smooth surfaces and leaves them glossy; on
    // rough ground it beads and soaks in, which only takes the edge off.
    roughness = lerp(roughness, min(roughness, lerp(0.12, 0.55, porosity)), wetness * 0.85);
}

// Rings from rain drops landing on standing water at world position `xz`: a
// tilt of the surface normal (in x and z), already scaled by how hard it rains.
float2 rain_ripples(float2 xz)
{
    float rain = g_frame.weather.x;
    if (rain <= 0.01)
        return 0.0;
    float2 tilt = 0.0;
    [unroll]
    for (int layer = 0; layer < 2; layer++)
    {
        // Two grids of cells, one drop per cell per period, so that rings
        // overlap irregularly.
        float2 p = xz * (layer == 0 ? 2.6 : 3.9) + layer * 7.31;
        int2 cell = int2(floor(p));
        for (int y = -1; y <= 1; y++)
        {
            for (int x = -1; x <= 1; x++)
            {
                int2 c = cell + int2(x, y);
                uint h = hash3(int3(c, layer));
                float2 center = float2(c) + float2(hash_to_float(h), hash_to_float(pcg(h)));
                float age = frac(g_frame.time * 1.3 + hash_to_float(pcg(h + 1u)));
                // Fewer drops when the rain is light.
                if (hash_to_float(pcg(h + 2u)) > rain)
                    continue;
                float2 d = p - center;
                float r = length(d);
                float front = r - age * 0.9;
                float ring = sin(front * 38.0) * exp(-front * front * 90.0) * (1.0 - age) * (1.0 - age);
                tilt += d / max(r, 1e-3) * ring;
            }
        }
    }
    return tilt * 0.35;
}

// How far wind moves a vertex of a plant at `world`, whose root is at
// `root`, at `time` seconds: the whole plant leans and sways with the gusts,
// more the taller it is, and its leaves flutter.
float3 foliage_sway(float3 world, float3 root, float time)
{
    float2 wind = g_frame.wind.xy;
    float speed = length(wind);
    if (speed < 0.05)
        return 0.0;
    float2 along = wind / speed;
    float height = max(world.y - root.y, 0.0);
    // Each plant has its own phase, so a stand does not move in lockstep.
    float phase = dot(root.xz, float2(0.113, 0.071));
    float gust = 0.65 + 0.35 * sin(time * 0.55 + phase * 0.3) * sin(time * 0.23 + phase);
    float sway = 1.0 + 0.3 * sin(time * (1.1 + 4.0 / (height + 2.0)) + phase);
    float bend = 0.00025 * height * height * speed * gust * sway;
    float3 offset = float3(along.x, 0.0, along.y) * bend;
    // Leaves flutter faster, independently, by a few centimeters.
    float flutter = sin(time * 7.0 + dot(world, float3(1.7, 2.3, 1.3))) * 0.004 * speed * min(height, 1.5);
    offset += float3(0.3, 1.0, -0.2) * flutter;
    return offset;
}

// Leaves through the year. Deciduous foliage turns gold, orange and rust in
// autumn (`variation` in 0..1 picks which, per plant or per leaf) and is
// withered brown in winter; evergreen needles only darken and dull in the cold.
float3 seasonal_foliage(float3 albedo, uint flags, float variation)
{
    float greenness = g_frame.season.x;
    float autumn = g_frame.season.y;
    float brightness = luminance(albedo);
    if ((flags & MATERIAL_DECIDUOUS) != 0)
    {
        float3 gold = brightness * float3(2.3, 1.45, 0.25);
        float3 rust = brightness * float3(2.4, 0.75, 0.22);
        float3 turned = lerp(gold, rust, smoothstep(0.35, 0.9, variation));
        float turn = saturate(autumn * 1.4 - variation * 0.4);
        albedo = lerp(albedo, turned, turn);
        float3 withered = brightness * float3(1.45, 1.05, 0.7);
        float dormant = saturate((0.75 - greenness) / 0.55) * (1.0 - autumn);
        albedo = lerp(albedo, withered, dormant * 0.9);
    }
    else if ((flags & MATERIAL_EVERGREEN) != 0)
    {
        float cold = saturate((0.75 - greenness) / 0.55);
        albedo *= lerp(1.0, float3(0.78, 0.86, 0.8), cold);
    }
    return albedo;
}

// Grass through the year: lush green in early summer, drier in August,
// golden in autumn and straw in winter. `variation` (0..1) varies it across
// a meadow.
float3 seasonal_grass(float3 albedo, float variation)
{
    float greenness = g_frame.season.x;
    float autumn = g_frame.season.y;
    float brightness = luminance(albedo);
    float3 straw = brightness * float3(1.75, 1.3, 0.72);
    float3 golden = brightness * float3(1.9, 1.35, 0.45);
    float dry = saturate((0.95 - greenness) / 0.75 + (variation - 0.5) * 0.3);
    albedo = lerp(albedo, straw, dry * 0.85);
    albedo = lerp(albedo, golden, autumn * (0.4 + 0.4 * variation));
    return albedo;
}

#endif
