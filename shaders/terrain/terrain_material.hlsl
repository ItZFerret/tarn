// What the ground of a landscape looks like.
//
// The landscape's meshes carry no material of their own. Instead this file
// decides, at every point, which kinds of ground are there (grass, forest
// floor, rock, scree, sand, pebbles, snow, mud) from the shape of the land and
// four masks, and blends their textures. Rasterization and ray hits both come
// through here, so the two always agree.
//
// The Rust side is crates/tarn_render/src/landscape.rs.
#ifndef TARN_TERRAIN_MATERIAL_HLSL
#define TARN_TERRAIN_MATERIAL_HLSL

#include "core/frame.hlsl"
#include "core/brdf.hlsl"
#include "core/climate.hlsl"

// Textures for one kind of ground. Mirrors `LayerInfo` in landscape.rs.
struct GroundLayer
{
    uint near_albedo; // rgb = color, a = height
    uint near_normal;
    uint near_arm;    // r = occlusion, g = roughness
    float near_scale; // 1 / tile size in meters
    uint far_albedo;
    uint far_normal;
    uint far_arm;
    float far_scale;
    float3 tint; // multiplies the color
    float _pad;
};

static const uint GROUND_KINDS = 8;
static const uint GROUND_GRASS = 0;
static const uint GROUND_FOREST = 1;
static const uint GROUND_CLIFF = 2;
static const uint GROUND_SCREE = 3;
static const uint GROUND_SAND = 4;
static const uint GROUND_PEBBLES = 5;
static const uint GROUND_SNOW = 6;
static const uint GROUND_MUD = 7;

// Texture coordinate in the landscape's height and mask textures.
float2 terrain_uv(float2 xz)
{
    return xz * g_frame.terrain_extent.y + 0.5;
}

// Whether a world position is over the landscape.
bool on_terrain(float2 xz)
{
    return g_frame.terrain_extent.w > 0.0 && max(abs(xz.x), abs(xz.y)) < g_frame.terrain_extent.x;
}

// Ground height in meters at a world position.
float terrain_height(float2 xz)
{
    Texture2D<float> heights = ResourceDescriptorHeap[g_frame.terrain_heights];
    return heights.SampleLevel(g_linear_clamp, terrain_uv(xz), 0.0);
}

float terrain_hash(float2 p)
{
    p = frac(p * float2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return frac(p.x * p.y);
}

// Smooth random values in 0..1 that change about once per unit of `p`.
float terrain_noise(float2 p)
{
    float2 cell = floor(p);
    float2 f = frac(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    float a = terrain_hash(cell);
    float b = terrain_hash(cell + float2(1.0, 0.0));
    float c = terrain_hash(cell + float2(0.0, 1.0));
    float d = terrain_hash(cell + float2(1.0, 1.0));
    return lerp(lerp(a, b, u.x), lerp(c, d, u.x), u.y);
}

float terrain_fbm(float2 p)
{
    return terrain_noise(p) * 0.6 + terrain_noise(p * 2.3 + 17.0) * 0.28 + terrain_noise(p * 5.1 + 41.0) * 0.12;
}

// How a texture lookup is filtered: with screen-space derivatives of the
// projected position in pixel shaders, by the size of the ray's footprint
// (meters) everywhere else.
struct GroundFilter
{
    float2 dx;
    float2 dy;
    float footprint;
};

float4 ground_texel(uint index, float2 p, float scale, GroundFilter lookup)
{
    Texture2D<float4> tile = ResourceDescriptorHeap[NonUniformResourceIndex(index)];
#ifdef MATERIAL_IMPLICIT_LOD
    return tile.SampleGrad(g_aniso_wrap, p * scale, lookup.dx * scale, lookup.dy * scale);
#else
    return tile.SampleLevel(g_linear_wrap, p * scale, log2(max(lookup.footprint * scale * 2048.0, 1.0)));
#endif
}

// Rock varies on scales its tiled texture cannot show: bands of strata
// across a face, dark streaks where water runs down it, and warmer and
// cooler stretches of mountainside. A color multiplier around 1.
float3 rock_variation(float3 position, float region)
{
    // Strata follow height, bent by a slow warp so they are not level lines.
    float warp = (terrain_fbm(position.xz / 140.0) - 0.5) * 60.0;
    float layer = (position.y + warp) / 9.0;
    float band = terrain_noise(float2(layer, 0.37)) * 0.65 + terrain_noise(float2(layer * 3.1, 5.3)) * 0.35;
    float3 strata = lerp(float3(0.82, 0.83, 0.85), float3(1.18, 1.1, 0.98), band);
    // Streaks run down the fall line: long in y, narrow across.
    float across = dot(position.xz, float2(0.71, 0.71));
    float streak = terrain_fbm(float2(across / 2.5, position.y / 45.0));
    float stain = lerp(1.0, 0.62, smoothstep(0.55, 0.8, streak));
    // Whole mountainsides: iron-warm here, cool grey there.
    float3 tone = lerp(float3(1.08, 1.0, 0.9), float3(0.9, 0.95, 1.03), smoothstep(0.3, 0.7, region));
    return strata * stain * tone;
}

// One kind of ground at one point.
struct GroundSample
{
    float3 albedo;
    float height;     // 0 (gaps) to 1 (tops), for blending kinds by relief
    float2 bump;      // tangent-space normal xy
    float occlusion;
    float roughness;
};

GroundSample empty_ground()
{
    GroundSample s;
    s.albedo = 0.0;
    s.height = 0.0;
    s.bump = 0.0;
    s.occlusion = 0.0;
    s.roughness = 0.0;
    return s;
}

void add_ground_textures(inout GroundSample s, uint albedo, uint normal, uint arm, float scale, float weight,
                         float2 p, GroundFilter lookup)
{
    float4 color = ground_texel(albedo, p, scale, lookup);
    s.albedo += color.rgb * weight;
    s.height += color.a * weight;
#ifdef MATERIAL_IMPLICIT_LOD
    s.bump += (ground_texel(normal, p, scale, lookup).xy * 2.0 - 1.0) * weight;
    float2 occlusion_roughness = ground_texel(arm, p, scale, lookup).rg;
    s.occlusion += occlusion_roughness.x * weight;
    s.roughness += occlusion_roughness.y * weight;
#else
    // Secondary rays see the ground blurred: color is enough.
    s.occlusion += weight;
    s.roughness += 0.85 * weight;
#endif
}

// One kind of ground projected along one axis. `far_blend` goes from 0 near
// the camera (small detailed tile) to 1 far away (large tile).
GroundSample sample_ground(GroundLayer layer, float far_blend, float view_distance, float2 p, GroundFilter lookup)
{
    GroundSample s = empty_ground();
    if (far_blend < 1.0)
        add_ground_textures(s, layer.near_albedo, layer.near_normal, layer.near_arm, layer.near_scale,
                            1.0 - far_blend, p, lookup);
    if (far_blend > 0.0)
    {
        // A tile of fixed size repeats visibly across a distant hillside, so
        // the far tile doubles in size each time the distance doubles: there
        // are never more than a handful of copies across the view.
        float level = max(log2(view_distance * layer.far_scale / 6.0), 0.0);
        float octave = floor(level);
        float next = smoothstep(0.5, 1.0, level - octave);
        float scale = layer.far_scale * exp2(-octave);
        if (next < 1.0)
            add_ground_textures(s, layer.far_albedo, layer.far_normal, layer.far_arm, scale,
                                far_blend * (1.0 - next), p, lookup);
        if (next > 0.0)
            add_ground_textures(s, layer.far_albedo, layer.far_normal, layer.far_arm, scale * 0.5,
                                far_blend * next, p, lookup);
    }
    s.albedo *= layer.tint;
    return s;
}

// Lets `kind` cover `amount` (0..1) of whatever is there already.
void cover_ground(inout float weights[GROUND_KINDS], uint kind, float amount)
{
    amount = saturate(amount);
    for (uint i = 0; i < GROUND_KINDS; i++)
        weights[i] *= 1.0 - amount;
    weights[kind] += amount;
}

// The surface of the landscape at `position`. `normal` is the smooth normal
// of the heightfield there.
Surface evaluate_terrain(float3 position, float3 normal, float3 geometric_normal)
{
    StructuredBuffer<GroundLayer> layers = ResourceDescriptorHeap[g_frame.terrain_layers];
    Texture2D<float4> mask_texture = ResourceDescriptorHeap[g_frame.terrain_masks];
    float4 masks = mask_texture.SampleLevel(g_linear_clamp, terrain_uv(position.xz), 0.0);
    float wetness = masks.r;
    float sediment = masks.g;
    float vegetation = masks.a;

    float view_distance = distance(position, g_frame.camera_position.xyz);
    GroundFilter filter_x, filter_y, filter_z;
#ifdef MATERIAL_IMPLICIT_LOD
    float bias = exp2(g_frame.mip_bias);
    float3 dpdx = ddx(position) * bias;
    float3 dpdy = ddy(position) * bias;
    float far_blend = smoothstep(12.0, 55.0, view_distance);
    float footprint = 0.0;
#else
    float3 dpdx = 0.0;
    float3 dpdy = 0.0;
    float far_blend = 1.0;
    float footprint = view_distance * 0.004;
#endif
    // Projections along the three axes. Textures stand upright on the side
    // projections (v runs down, so it is minus world y).
    static const float2 UPRIGHT = float2(1.0, -1.0);
    filter_x.dx = dpdx.zy * UPRIGHT;
    filter_x.dy = dpdy.zy * UPRIGHT;
    filter_x.footprint = footprint;
    filter_y.dx = dpdx.xz;
    filter_y.dy = dpdy.xz;
    filter_y.footprint = footprint;
    filter_z.dx = dpdx.xy * UPRIGHT;
    filter_z.dy = dpdy.xy * UPRIGHT;
    filter_z.footprint = footprint;

    // --- Which kinds of ground are here ---
    float altitude = position.y - g_frame.ocean.x;
    float steepness = 1.0 - normal.y; // 0 level, 0.29 at 45 degrees, 0.5 at 60
    float patches = terrain_fbm(position.xz / 19.0);
    float region = terrain_fbm(position.xz / 160.0);
    float tree_line = g_frame.terrain_params.y;

    float weights[GROUND_KINDS];
    for (uint i = 0; i < GROUND_KINDS; i++)
        weights[i] = 0.0;
    weights[GROUND_GRASS] = 1.0;

    cover_ground(weights, GROUND_FOREST, smoothstep(0.3, 0.6, vegetation + (patches - 0.5) * 0.3));
    // Above the tree line grass thins out into stones; debris also gathers
    // below cliffs.
    float alpine = smoothstep(tree_line - 90.0, tree_line + 110.0, altitude + (region - 0.5) * 220.0);
    float stones = alpine * smoothstep(0.35, 0.65, patches + (alpine - 0.5) * 0.7);
    float debris = smoothstep(0.5, 0.85, sediment) * smoothstep(0.1, 0.22, steepness);
    cover_ground(weights, GROUND_SCREE, max(stones, debris));
    cover_ground(weights, GROUND_MUD, smoothstep(0.3, 0.7, wetness + (patches - 0.5) * 0.2));
    cover_ground(weights, GROUND_PEBBLES, smoothstep(0.8, 0.97, wetness) * smoothstep(1.5, 5.0, altitude));
    float beach = 1.0 - smoothstep(1.2, 3.8, altitude + (patches - 0.5) * 1.6);
    cover_ground(weights, GROUND_SAND, beach);
    float cliff = smoothstep(0.2, 0.34, steepness + (patches - 0.5) * 0.06);
    cover_ground(weights, GROUND_CLIFF, cliff);
    // Snow lies above the season's snow line (see core/climate.hlsl). The
    // breakup mixes a large and a small scale so its edge is both lobed and
    // ragged.
    float snow = snow_cover(altitude, normal.y, region * 0.7 + patches * 0.3);
    cover_ground(weights, GROUND_SNOW, snow);

    // --- Their textures ---
    float3 axis = pow(abs(normal), 4.0);
    axis /= axis.x + axis.y + axis.z;

    GroundSample samples[GROUND_KINDS];
    float3 bumps[GROUND_KINDS];
    float top = 0.0;
    for (uint k = 0; k < GROUND_KINDS; k++)
    {
        samples[k] = empty_ground();
        bumps[k] = 0.0;
        if (weights[k] <= 0.004)
            continue;
        GroundLayer layer = layers[k];
        if (k == GROUND_CLIFF)
        {
            // Rock faces are too steep for a texture laid level on the map:
            // project it from the sides as well and mix by facing.
            GroundSample s = empty_ground();
            if (axis.x > 0.02)
            {
                GroundSample side = sample_ground(layer, far_blend, view_distance, position.zy * UPRIGHT, filter_x);
                s.albedo += side.albedo * axis.x;
                s.height += side.height * axis.x;
                s.occlusion += side.occlusion * axis.x;
                s.roughness += side.roughness * axis.x;
                bumps[k] += float3(0.0, side.bump.y, side.bump.x) * axis.x;
            }
            if (axis.z > 0.02)
            {
                GroundSample side = sample_ground(layer, far_blend, view_distance, position.xy * UPRIGHT, filter_z);
                s.albedo += side.albedo * axis.z;
                s.height += side.height * axis.z;
                s.occlusion += side.occlusion * axis.z;
                s.roughness += side.roughness * axis.z;
                bumps[k] += float3(side.bump.x, side.bump.y, 0.0) * axis.z;
            }
            if (axis.y > 0.02)
            {
                GroundSample level = sample_ground(layer, far_blend, view_distance, position.xz, filter_y);
                s.albedo += level.albedo * axis.y;
                s.height += level.height * axis.y;
                s.occlusion += level.occlusion * axis.y;
                s.roughness += level.roughness * axis.y;
                bumps[k] += float3(level.bump.x, 0.0, -level.bump.y) * axis.y;
            }
            float covered = max(dot(axis, step(0.02, axis)), 1e-3);
            s.albedo /= covered;
            s.height /= covered;
            s.occlusion /= covered;
            s.roughness /= covered;
            bumps[k] /= covered;
            s.albedo *= rock_variation(position, region);
            samples[k] = s;
        }
        else
        {
            samples[k] = sample_ground(layer, far_blend, view_distance, position.xz, filter_y);
            bumps[k] = float3(samples[k].bump.x, 0.0, -samples[k].bump.y);
            if (k == GROUND_GRASS)
                samples[k].albedo = seasonal_grass(samples[k].albedo, patches);
            else if (k == GROUND_FOREST)
                samples[k].albedo = lerp(samples[k].albedo, seasonal_grass(samples[k].albedo, patches), 0.6);
            else if (k == GROUND_SNOW)
            {
                // The snow photographs have grass and soil showing through;
                // where the season has laid it deep, keep only their relief.
                float shade = smoothstep(0.15, 0.75, luminance(samples[k].albedo));
                samples[k].albedo = lerp(samples[k].albedo, SNOW_ALBEDO * (0.82 + 0.18 * shade), 0.8);
            }
            else if (k == GROUND_SCREE)
                samples[k].albedo *= rock_variation(position, region);
        }
        top = max(top, samples[k].height + weights[k]);
    }

    // Blend by relief: where two kinds meet, the one that stands taller in
    // its texture shows, so sand lies between pebbles instead of fading
    // through them.
    static const float BLEND_DEPTH = 0.2;
    float3 albedo = 0.0;
    float3 bump = 0.0;
    float occlusion = 0.0;
    float roughness = 0.0;
    float total = 0.0;
    for (uint j = 0; j < GROUND_KINDS; j++)
    {
        if (weights[j] <= 0.004)
            continue;
        float share = max(samples[j].height + weights[j] - (top - BLEND_DEPTH), 0.0);
        albedo += samples[j].albedo * share;
        bump += bumps[j] * share;
        occlusion += samples[j].occlusion * share;
        roughness += samples[j].roughness * share;
        total += share;
    }
    total = max(total, 1e-4);
    albedo /= total;
    bump /= total;
    occlusion /= total;
    roughness /= total;

    // Whole hillsides differ a little in color: drier here, richer there.
    albedo *= 0.82 + 0.36 * terrain_fbm(position.xz / 430.0 + 7.0);

    // Far away, where trees are no longer drawn, forest looks like its canopy.
    float canopy_distance = g_frame.terrain_params.z;
    if (canopy_distance > 0.0)
    {
        // The same goes for rays that do not see the trees.
        float beyond_trees = (g_ray_mask & RAY_MASK_PROPS) != 0 ? smoothstep(canopy_distance * 0.75, canopy_distance, view_distance) : 1.0;
        float canopy = weights[GROUND_FOREST] * beyond_trees;
        float3 canopy_color = float3(0.028, 0.048, 0.02) * (0.7 + 0.6 * patches);
        canopy_color = seasonal_foliage(canopy_color, MATERIAL_EVERGREEN, patches);
        // Snow caught in the branches.
        canopy_color = lerp(canopy_color, SNOW_ALBEDO * 0.7, snow * 0.55);
        albedo = lerp(albedo, canopy_color, canopy * 0.92);
        roughness = lerp(roughness, 0.9, canopy);
        bump *= 1.0 - canopy;
    }

    // Wet ground is darker and shinier. Everything below the waterline is
    // soaked; a strip of beach above it is wet from the waves.
    float soaked = max(wetness, 1.0 - smoothstep(0.1, 1.3, altitude));
    soaked *= 1.0 - weights[GROUND_SNOW];
    albedo *= lerp(1.0, 0.55, soaked);
    float sheen = soaked * smoothstep(-0.3, 0.05, altitude) * (1.0 - smoothstep(0.85, 0.97, wetness));
    roughness = lerp(roughness, 0.3, sheen * 0.7);
    // Rain wets everything that is not under snow.
    wet_surface(albedo, roughness, 1.0 - weights[GROUND_CLIFF] * 0.6, g_frame.weather.z * (1.0 - weights[GROUND_SNOW]));

    // After enough rain, water stands in hollows on level ground.
    float3 shading_normal = normalize(normal + bump);
    float puddle = 0.0;
    if (g_frame.weather.w > 0.0)
    {
        // Water runs off crests and gathers where the ground dips: compare
        // the height here with the average a few meters around.
        static const float REACH = 3.0;
        float around = terrain_height(position.xz + float2(REACH, 0.0)) + terrain_height(position.xz - float2(REACH, 0.0))
                     + terrain_height(position.xz + float2(0.0, REACH)) + terrain_height(position.xz - float2(0.0, REACH));
        float dip = around * 0.25 - terrain_height(position.xz);
        float hollows = terrain_fbm(position.xz / 5.0) * 0.6 + wetness * 0.3 + smoothstep(-0.02, 0.08, dip) * 0.45;
        float threshold = 1.2 - 0.6 * g_frame.weather.w;
        puddle = smoothstep(threshold, threshold + 0.06, hollows);
        puddle *= 1.0 - smoothstep(0.012, 0.05, steepness);
        puddle *= (1.0 - weights[GROUND_SNOW]) * (1.0 - weights[GROUND_CLIFF]) * smoothstep(0.6, 1.5, altitude);
        if (puddle > 0.0)
        {
#ifdef MATERIAL_IMPLICIT_LOD
            float2 ripples = rain_ripples(position.xz);
#else
            float2 ripples = 0.0;
#endif
            albedo *= lerp(1.0, 0.25, puddle);
            roughness = lerp(roughness, 0.02, puddle);
            shading_normal = normalize(lerp(shading_normal, normalize(float3(ripples.x, 1.0, ripples.y)), puddle));
        }
    }

    Surface s;
    s.position = position;
    s.normal = shading_normal;
    s.geometric_normal = geometric_normal;
    // Small-scale shadowing in the texture darkens the surface a little.
    s.diffuse_albedo = albedo * lerp(1.0, occlusion, 0.6);
    s.f0 = 0.04;
    s.roughness = clamp(roughness, MIN_ROUGHNESS, 1.0);
    s.emissive = 0.0;
    s.opacity = 1.0;
    return s;
}

#endif
