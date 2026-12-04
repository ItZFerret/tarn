// The interactive ripple simulation (crates/tarn_render/src/ripples.rs): a
// square window of water heights around the camera, stepped each frame by
// the wave equation, that things dropped into the water disturb. The water
// shaders tilt their normals by its slopes (water_ripple_slope in
// water/water_shading.hlsl).
//
// Three height textures take turns: this frame's result is written from the
// previous two. When the window follows the camera it moves by whole cells,
// and the old heights are read `p_shift` (and, two steps back,
// `p_previous_shift`) cells over so the ripples stay put in the world.
#include "core/frame.hlsl"

cbuffer Pass : register(b2)
{
    uint p_current;  // Texture2D<float>, heights one step ago (m)
    uint p_previous; // Texture2D<float>, heights two steps ago
    uint p_output;   // RWTexture2D<float>, the new heights
    uint p_cells;    // cells across the window
    int2 p_shift;    // cells the window moved since the last step
    float p_courant; // (wave speed * time step / cell size)^2, below 0.5
    float p_damping; // fraction of the motion kept each step
    float4 p_drops[4]; // xy = window cell of a drop's center, z = radius (cells), w = depth pushed (m); w = 0: none
    uint p_valid;      // bit 0: `p_current` holds heights, bit 1: `p_previous` does (else still water)
    uint p_pad0;
    int2 p_previous_shift; // cells the window moved over the last two steps
};

float height_at(Texture2D<float> heights, int2 cell, uint valid_bit)
{
    if ((p_valid & valid_bit) == 0 || any(cell < 0) || any(cell >= int(p_cells)))
        return 0.0;
    return heights[cell];
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    int2 cell = int2(id.xy);
    if (any(cell >= int(p_cells)))
        return;
    Texture2D<float> current = ResourceDescriptorHeap[p_current];
    Texture2D<float> previous = ResourceDescriptorHeap[p_previous];
    RWTexture2D<float> output = ResourceDescriptorHeap[p_output];

    int2 source = cell + p_shift;
    float center = height_at(current, source, 1);
    float neighbors = height_at(current, source + int2(1, 0), 1) + height_at(current, source - int2(1, 0), 1)
                    + height_at(current, source + int2(0, 1), 1) + height_at(current, source - int2(0, 1), 1);
    float laplacian = neighbors - 4.0 * center;
    float before = height_at(previous, cell + p_previous_shift, 2);
    float next = (2.0 * center - before + p_courant * laplacian) * p_damping;

    for (uint i = 0; i < 4; i++)
    {
        float4 drop = p_drops[i];
        if (drop.w == 0.0)
            continue;
        float2 offset = (float2(cell) + 0.5 - drop.xy) / max(drop.z, 0.5);
        next -= drop.w * exp(-dot(offset, offset));
    }
    // Ripples fade out toward the window's edges instead of reflecting off them.
    float2 edge = min(float2(cell), float2(p_cells - 1 - cell)) / 24.0;
    next *= saturate(min(edge.x, edge.y));
    output[cell] = next;
}
