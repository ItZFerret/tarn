// Draws the ocean.
//
// The surface mesh needs no vertex data: it is a stack of square grids
// centered on the camera, each with cells twice the size of the one before
// (a "clipmap"), so triangles stay roughly the same size on screen from the
// camera's feet to the horizon. One instance is drawn per level and vertex
// positions are computed from the vertex number. Each level has a hole where
// the finer level sits, and near its outer edge its vertices slide onto the
// coarser level's grid so the two meet without gaps.
#include "water/ocean_common.hlsl"
#include "water/water_shading.hlsl"

cbuffer Pass : register(b2)
{
    OceanConstants p_ocean;
    WaterScreen p_screen;
};

struct VsOut
{
    float4 position : SV_Position;
    float3 world : WORLD;
    float2 rest : REST; // where this water sits when the sea is calm
    float4 clip : CLIP;
    float4 prev_clip : PREVCLIP;
};

struct PsOut
{
    float4 color : SV_Target0;
    float4 motion : SV_Target1;
};

// How much of the open sea's waves reach the water resting at `xz`: waves
// cannot be much taller than the water is deep, so they die down over the
// shallows and only lap at the shore.
float shelter(float2 xz)
{
    if (!on_terrain(xz))
        return 1.0;
    float depth = p_ocean.sea_level - terrain_height(xz);
    return lerp(0.06, 1.0, smoothstep(0.0, 9.0, depth));
}

// The corner of a level's grid: the camera position snapped to two cells,
// so that every level's vertices also lie on the next coarser level's grid.
float2 level_origin(float cell)
{
    return floor(g_frame.camera_position.xz / (2.0 * cell)) * (2.0 * cell);
}

VsOut vs_main(uint vertex_id : SV_VertexID, uint level : SV_InstanceID)
{
    float cells = p_ocean.grid_cells;
    float half_cells = 0.5 * cells;
    uint side = uint(cells) + 1;
    float2 index = float2(vertex_id % side, vertex_id / side);
    float cell = p_ocean.grid_cell * exp2(float(level));
    float2 camera = g_frame.camera_position.xz;
    float2 grid = index - half_cells;
    float2 xz = level_origin(cell) + grid * cell;

    // Vertices strictly inside the finer level's square are not drawn: a
    // triangle with an invalid vertex is discarded.
    bool hidden = false;
    if (level > 0)
    {
        float finer = 0.5 * cell;
        hidden = all(abs(xz - level_origin(finer)) < (half_cells - 0.25) * finer);
    }

    // Toward the outer edge, move odd vertices onto their even neighbors,
    // which is where the coarser level has its vertices.
    float2 from_camera = abs(xz - camera);
    float reach = (half_cells - 2.0) * cell;
    float morph = saturate((max(from_camera.x, from_camera.y) - 0.7 * reach) / (0.25 * reach));
    xz -= frac(index * 0.5) * 2.0 * cell * morph;
    float footprint = cell * (1.0 + morph);

    // The outermost ring of the last level reaches the horizon.
    if (level + 1 >= uint(p_ocean.grid_levels) && any(abs(grid) >= half_cells))
    {
        xz = camera + normalize(xz - camera) * 150000.0;
        footprint = 1.0e6;
    }

    float3 world = float3(xz.x, p_ocean.sea_level, xz.y) + sample_ocean_displacement(p_ocean, xz, footprint) * shelter(xz);

    VsOut output;
    output.world = world;
    output.rest = xz;
    output.position = mul(g_frame.view_proj, float4(world, 1.0));
    output.clip = mul(g_frame.view_proj_no_jitter, float4(world, 1.0));
    output.prev_clip = mul(g_frame.prev_view_proj_no_jitter, float4(world, 1.0));
    if (hidden)
        output.position = asfloat(0x7fc00000u);
    return output;
}

PsOut ps_main(VsOut input)
{
    OceanSurface surface = sample_ocean_surface(p_ocean, input.rest, ddx(input.rest), ddy(input.rest));

    float calm = shelter(input.rest);
    surface.slope *= calm;

    WaterPoint water;
    water.position = input.world;
    water.normal = normalize(float3(-surface.slope.x, 1.0, -surface.slope.y));
    water.foam = surface.foam * calm;
    water.variance = surface.variance * calm * calm;
    water.height = input.world.y - p_ocean.sea_level;
    water.view_depth = input.clip.w;
    water.rest = input.rest;
    water.surf = 1.0;

    PsOut output;
    output.color = float4(expose(shade_water(water, p_screen, input.position.xy)), 1.0);
    float2 uv = ndc_to_uv(input.clip.xy / input.clip.w);
    float2 prev_uv = ndc_to_uv(input.prev_clip.xy / input.prev_clip.w);
    output.motion = float4(prev_uv - uv, input.prev_clip.w - input.clip.w, 0.0);
    return output;
}
