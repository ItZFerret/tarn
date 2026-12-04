// Per-frame constants (b1). Mirrors `FrameConstants` in
// crates/tarn_render/src/frame.rs; keep the two in step.
#ifndef TARN_CORE_FRAME_HLSL
#define TARN_CORE_FRAME_HLSL

#include "core/bindings.hlsl"
#include "core/math.hlsl"

struct FrameConstants
{
    float4x4 view_proj;                // world -> clip, with sub-pixel jitter
    float4x4 inv_view_proj;            // clip -> world, with jitter
    float4x4 view_proj_no_jitter;      // world -> clip, this frame
    float4x4 prev_view_proj_no_jitter; // world -> clip, previous frame
    float4x4 view;                     // world -> view
    float4x4 inv_view;                 // view -> world
    float4x4 proj;                     // view -> clip, with jitter
    float4x4 inv_proj;                 // clip -> view, with jitter

    float4 camera_position;      // xyz world position, w = near plane distance
    float4 prev_camera_position; // xyz, w unused
    float4 sun_direction;        // xyz unit vector toward the sun, w = cos(angular radius)
    float4 sun_illuminance;      // rgb illuminance at the top of the atmosphere (lux), w = angular radius
    float4 render_size;          // xy = render resolution, zw = 1 / xy
    float4 display_size;         // xy = display resolution, zw = 1 / xy
    float4 jitter;               // xy = this frame's jitter in pixels, zw = previous frame's

    float time;        // seconds since start
    float delta_time;  // seconds since the previous frame
    uint frame_index;
    float exposure;    // scene luminance (nits) -> display-referred value; see expose()

    uint instance_buffer; // StructuredBuffer<InstanceInfo>
    uint mesh_buffer;     // StructuredBuffer<MeshInfo>
    uint material_buffer; // StructuredBuffer<MaterialInfo>
    uint tlas;            // RaytracingAccelerationStructure

    float mip_bias;       // texture LOD bias that compensates for upscaling
    uint terrain_heights; // Texture2D<float>, ground height in meters; see terrain/terrain_material.hlsl
    uint terrain_masks;   // Texture2D, wetness / sediment / shore distance / vegetation
    uint terrain_layers;  // StructuredBuffer<GroundLayer>

    uint transmittance_lut; // Texture2D, see sky/atmosphere.hlsl
    uint multiscatter_lut;  // Texture2D
    uint sky_view_lut;      // Texture2D
    uint aerial_volume;     // Texture3D

    float4 atmosphere; // x = air density scale, y = haze density scale, z = ozone scale, w = aerial perspective range (m)

    uint cloud_base_noise;   // Texture3D, see clouds/noise_gen.hlsl
    uint cloud_detail_noise; // Texture3D
    uint cloud_shadow_map;   // Texture2D<float>, see cloud_shadow() in sky/sky.hlsl
    uint cloud_environment;  // Texture2D, the clouds as a panorama around the camera

    float4 cloud_layer;  // x = base altitude (m), y = top altitude (m), z = coverage (0 = no clouds), w = density scale
    float4 cloud_wind;   // xy = how far the wind has carried the clouds (m), zw unused
    float4 cloud_shadow; // xy = world xz at the shadow map's center, z = 1 / its width (m), w = average sunlight through the layer

    float4 ocean;            // x = sea level (m), y = 1 if there is an ocean else 0,
                             // z = index of a StructuredBuffer<OceanConstants> (water/ocean_common.hlsl) or -1, w unused
    float4 water_absorption; // rgb = light absorbed per meter of water (as an exponent)
    float4 water_scatter;    // rgb = fraction of incoming light deep water sends back up

    float4 terrain_extent; // x = half the landscape's side (m), y = world meters -> texture coordinate scale, z = cell size (m), w = 1 if there is a landscape
    float4 terrain_params; // x unused (the snow line is season.w), y = tree line (m), z = distance beyond which forest shows as canopy (m), w unused

    // The sky at night, and what season and weather do to the world. The
    // "sun" fields above hold whichever body lights the scene: the moon
    // takes over once the sun is well below the horizon.
    float4 moon_direction; // xyz = unit vector toward the moon, w = cos(angular radius)
    float4 moon_radiance;  // rgb = radiance of a fully lit point of the moon's disc above the atmosphere (nits), w = phase (0 new, 0.5 full)
    float4 celestial;      // xyz = unit vector toward the real sun (for the moon's phase), w = 1 if the moon is the key light
    float4 night_sky;      // x = star brightness, y = sky rotation about the pole (radians), z = latitude (radians), w = lightning flash (0..1)
    float4 season;         // x = greenness (0..1), y = autumn (0..1), z = snow cover (0..1), w = snow line (m)
    float4 weather;        // x = rain (0..1), y = snowfall (0..1), z = surface wetness (0..1), w = puddles (0..1)
    float4 fog;            // x = density at the base (1/m), y = base altitude (m), z = thickness (m), w unused
    float4 wind;           // xy = wind velocity near the ground (m/s), zw unused

    uint inland_water_level; // Texture2D<float>, rivers' and lakes' surface elevation (m), or INVALID_INDEX; see water/underwater.hlsl
    uint light_buffer; // StructuredBuffer<LocalLight>, or INVALID_INDEX; see lighting/lights.hlsl
    uint light_count;
    uint ripple_heights;  // Texture2D<float>, interactive ripple heights (m); see water/ripples.hlsl
    float4 ripple_window; // xy = world xz of the ripple window's lowest corner, z = its width (m), w = cells across
};

ConstantBuffer<FrameConstants> g_frame : register(b1);

// World-space position of a pixel from its texture coordinate and depth-buffer value.
float3 world_from_depth(float2 uv, float depth)
{
    float4 world = mul(g_frame.inv_view_proj, float4(uv_to_ndc(uv), depth, 1.0));
    return world.xyz / world.w;
}

// Lighting is computed in physical units (nits), where the sun's disc is
// about a billion and a shaded rock about a hundred: far more range than a
// 16-bit float texture holds. So radiance is multiplied by the frame's
// exposure before it is stored ("pre-exposure"), which brings everything
// worth seeing to around 1, and is capped at what the texture can hold.
static const float MAX_EXPOSED = 32000.0;

float3 expose(float3 radiance)
{
    return min(radiance * g_frame.exposure, MAX_EXPOSED);
}

float3 unexpose(float3 exposed)
{
    return exposed / g_frame.exposure;
}

// Distance along the view direction for a depth-buffer value (reversed,
// infinite far plane: depth = near / distance).
float linear_depth(float depth)
{
    return g_frame.camera_position.w / max(depth, 1e-10);
}

#endif
