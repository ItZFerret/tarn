// Grass: blades made on the GPU around the camera, drawn into the G-buffer.
//
// Nothing is stored. The ground near the camera is divided into square
// tiles fixed in the world (one instance each); every tile holds the same
// number of candidate blades (vertices / 15), each placed, sized and turned
// by hashing its tile and number. A blade only stands where the landscape
// would show grass (gentle, dry, open ground below the tree line, not under
// snow), thinning out with distance until the ground texture takes over.
// Blades bend in the wind, turn with the seasons and are lit like any other
// surface; they are not in the ray-tracing scene, so they cast no shadows of
// their own.
//
// Root constants: g_root0 = tiles across the square, g_root1 = candidate
// blades per tile. The Rust side is in crates/tarn_render/src/renderer.rs
// (gbuffer_pass).
#define MATERIAL_IMPLICIT_LOD 1
#include "core/material.hlsl"
#include "geometry/gbuffer_output.hlsl"

static const float TILE = 4.0;        // meters
static const uint BLADE_VERTICES = 15; // two quads and a tip
static const float FULL_DENSITY_DISTANCE = 8.0;
static const float GRASS_DISTANCE = 30.0;

// Which level of the blade (0 root .. 3 tip) and which edge (0 left, 1
// right) each of a blade's vertices is.
static const uint2 BLADE_CORNERS[BLADE_VERTICES] = {
    uint2(0, 0), uint2(0, 1), uint2(1, 0), uint2(0, 1), uint2(1, 1), uint2(1, 0),
    uint2(1, 0), uint2(1, 1), uint2(2, 0), uint2(1, 1), uint2(2, 1), uint2(2, 0),
    uint2(2, 0), uint2(2, 1), uint2(3, 0),
};
static const float BLADE_LEVELS[4] = { 0.0, 0.42, 0.78, 1.0 };

struct VsOut
{
    float4 position : SV_Position;
    float3 world : WORLD;
    float3 normal : NORMAL;
    float4 clip : CLIP;
    float4 prev_clip : PREVCLIP;
    float2 blade : BLADE; // x = across the blade (-1..1), y = up it (0..1)
    nointerpolation float3 albedo : ALBEDO;
};

// How much grass grows at `xz` (0..1), and the ground's normal there.
float grass_amount(float2 xz, out float3 ground_normal, out float ground)
{
    ground_normal = float3(0.0, 1.0, 0.0);
    ground = 0.0;
    if (!on_terrain(xz))
        return 0.0;
    float cell = g_frame.terrain_extent.z;
    ground = terrain_height(xz);
    float dx = terrain_height(xz + float2(cell, 0.0)) - terrain_height(xz - float2(cell, 0.0));
    float dz = terrain_height(xz + float2(0.0, cell)) - terrain_height(xz - float2(0.0, cell));
    ground_normal = normalize(float3(-dx, 2.0 * cell, -dz));

    Texture2D<float4> mask_texture = ResourceDescriptorHeap[g_frame.terrain_masks];
    float4 masks = mask_texture.SampleLevel(g_linear_clamp, terrain_uv(xz), 0.0);
    float altitude = ground - g_frame.ocean.x;
    float steepness = 1.0 - ground_normal.y;
    float patches = terrain_fbm(xz / 19.0);
    float tree_line = g_frame.terrain_params.y;

    float amount = 1.0 - smoothstep(0.16, 0.28, steepness);
    amount *= smoothstep(1.8, 3.8, altitude);
    amount *= 1.0 - 0.85 * smoothstep(tree_line - 60.0, tree_line + 120.0, altitude);
    amount *= 1.0 - 0.8 * smoothstep(0.35, 0.65, masks.a);  // sparse on the forest floor
    amount *= 1.0 - smoothstep(0.3, 0.6, masks.r);          // none in mud or water
    amount *= smoothstep(0.15, 0.45, patches + 0.15);
    amount *= 1.0 - snow_cover(altitude, ground_normal.y, terrain_fbm(xz / 160.0) * 0.7 + patches * 0.3);
    return saturate(amount);
}

VsOut degenerate()
{
    VsOut output = (VsOut)0;
    output.position = float4(0.0, 0.0, -1.0, 1.0);
    return output;
}

// The wind's push on a blade `height` meters tall rooted at `root`.
float3 grass_wind(float3 root, float height, float time)
{
    float2 wind = g_frame.wind.xy;
    float speed = length(wind);
    float2 along = speed > 0.01 ? wind / speed : float2(1.0, 0.0);
    float phase = dot(root.xz, float2(0.37, 0.23));
    // Gusts roll across the meadow as waves.
    float wave = sin(dot(root.xz, along) * 0.35 - time * (1.0 + speed * 0.25)) * 0.5 + 0.5;
    float push = speed * (0.03 + 0.05 * wave) + 0.02 * sin(time * 2.3 + phase);
    float3 offset = float3(along.x, 0.0, along.y) * push;
    offset.xz += float2(sin(time * 3.1 + phase * 1.7), cos(time * 2.7 + phase)) * 0.015 * (0.3 + speed * 0.1);
    return offset * height;
}

VsOut vs_main(uint vertex_id : SV_VertexID, uint instance_id : SV_InstanceID)
{
    uint across = g_root0;
    float3 camera = g_frame.camera_position.xyz;
    int2 first = int2(floor(camera.xz / TILE)) - int(across / 2);
    int2 tile = first + int2(instance_id % across, instance_id / across);
    uint blade = vertex_id / BLADE_VERTICES;
    uint corner = vertex_id % BLADE_VERTICES;

    // Skip tiles outside the view (a sphere test in view space).
    float2 tile_center = (float2(tile) + 0.5) * TILE;
    float3 center = float3(tile_center.x, terrain_height(tile_center), tile_center.y);
    float3 view_center = mul(g_frame.view, float4(center, 1.0)).xyz;
    float radius = TILE * 0.75 + 1.5;
    if (view_center.z > radius
        || abs(view_center.x) > (-view_center.z + radius) / g_frame.proj[0][0] + radius
        || abs(view_center.y) > (-view_center.z + radius) / g_frame.proj[1][1] + radius)
        return degenerate();

    uint h = hash3(int3(tile, int(blade)));
    float r1 = hash_to_float(h);
    float r2 = hash_to_float(pcg(h + 1u));
    float r3 = hash_to_float(pcg(h + 2u));
    float r4 = hash_to_float(pcg(h + 3u));
    float r5 = hash_to_float(pcg(h + 4u));
    float r6 = hash_to_float(pcg(h + 5u));
    float2 xz = (float2(tile) + float2(r1, r2)) * TILE;

    // Fewer, wider blades farther out, none beyond GRASS_DISTANCE.
    float distance_xz = length(xz - camera.xz);
    float keep = saturate(1.0 - (distance_xz - FULL_DENSITY_DISTANCE) / (GRASS_DISTANCE - FULL_DENSITY_DISTANCE));
    keep *= keep;
    float3 ground_normal;
    float ground;
    float amount = grass_amount(xz, ground_normal, ground);
    // (Thin grass is shorter rather than much sparser.)
    float threshold = sqrt(amount) * keep;
    if (r3 >= threshold)
        return degenerate();
    // A blade does not pop up whole where it starts to be drawn: it grows
    // out of the ground as the camera nears (or the grass thickens), and
    // sinks back into it the other way.
    float grown = smoothstep(0.0, 0.12, threshold - r3);
    // Too small to see, and a blade of no height has no direction to
    // shade with (a NaN normal would reach the traced rays).
    if (grown < 0.05)
        return degenerate();

    float height = lerp(0.14, 0.5, r4 * r4) * (0.55 + 0.45 * amount) * grown;
    float width = 0.02 * (0.7 + 0.6 * r5) / sqrt(max(keep, 0.12)) * lerp(0.4, 1.0, grown);
    float angle = r6 * TAU;
    float3 side = float3(cos(angle), 0.0, sin(angle));
    float3 facing = float3(-side.z, 0.0, side.x);
    float3 root = float3(xz.x, ground - 0.03, xz.y);
    // Blades lean a little their own way, and the wind bends them further.
    float3 lean = facing * (r5 - 0.2) * 0.6 * height;

    uint2 at = BLADE_CORNERS[corner];
    float t = BLADE_LEVELS[at.x];
    float edge = at.x == 3 ? 0.0 : (at.y == 0 ? -1.0 : 1.0);
    float half_width = width * 0.5 * (1.0 - pow(t, 1.4) * 0.8);
    float bend = t * t; // the root stays put; the tip moves most

    float3 base_point = root + side * edge * half_width + float3(0.0, height * t, 0.0);
    float3 world = base_point + (lean + grass_wind(root, height, g_frame.time)) * bend;
    float3 prev_world = base_point + (lean + grass_wind(root, height, g_frame.time - g_frame.delta_time)) * bend;
    // Keep the blade's length roughly constant as it bends.
    float3 tip_shift = lean + grass_wind(root, height, g_frame.time);
    world.y -= dot(tip_shift.xz, tip_shift.xz) / max(height, 0.05) * 0.5 * bend;

    // The blade's face, rounded across its width, and blended toward the
    // ground's normal so that grass and ground shade alike from afar.
    float3 up_blade = normalize(float3(0.0, height, 0.0) + tip_shift * 2.0 * max(t, 0.3));
    float3 face = normalize(cross(side, up_blade));
    float3 normal = normalize(face + side * edge * 0.35);
    normal = normalize(lerp(normal, ground_normal, 0.45));

    // Color: dark at the root, lighter toward the tip, varying per blade.
    float3 albedo = float3(0.075, 0.13, 0.03) * (0.75 + 0.5 * r4);
    albedo = lerp(albedo, albedo * float3(1.5, 1.25, 0.7), smoothstep(0.6, 1.0, r1 * r6 + 0.2));
    albedo = seasonal_grass(albedo, r2);

    VsOut output;
    output.world = world;
    output.normal = normal;
    output.position = mul(g_frame.view_proj, float4(world, 1.0));
    output.clip = mul(g_frame.view_proj_no_jitter, float4(world, 1.0));
    output.prev_clip = mul(g_frame.prev_view_proj_no_jitter, float4(prev_world, 1.0));
    output.blade = float2(edge, t);
    output.albedo = albedo;
    return output;
}

GBufferOutput ps_main(VsOut input, bool front_face : SV_IsFrontFace)
{
    float3 normal = normalize(input.normal);
    float3 view = normalize(g_frame.camera_position.xyz - input.world);
    // Both faces of a blade are its front.
    if (dot(normal, view) < 0.0 && !front_face)
        normal = normalize(normal - 2.0 * dot(normal, view) * view * 0.5);

    float3 albedo = input.albedo;
    // Darker where the blades crowd together at the root.
    albedo *= lerp(0.35, 1.0, smoothstep(0.0, 0.6, input.blade.y));
    float roughness = 0.6;
    wet_surface(albedo, roughness, 0.6, g_frame.weather.z);

    Surface s;
    s.position = input.world;
    s.normal = normal;
    s.geometric_normal = normal;
    s.diffuse_albedo = albedo;
    s.f0 = 0.04;
    s.roughness = roughness;
    s.emissive = 0.0;
    s.opacity = 1.0;
    return encode_gbuffer(s, input.clip, input.prev_clip, 0.0);
}
