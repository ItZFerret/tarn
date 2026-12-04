// The ocean surface as the rest of the renderer sees it.
//
// Waves are simulated in the frequency domain (after Jerry Tessendorf,
// "Simulating Ocean Water"): the sea is a sum of thousands of sine waves
// whose heights follow a measured ocean spectrum, and an inverse FFT turns
// that sum into a tile of water every frame. Three tiles ("cascades") of
// very different sizes are layered so that the surface has both long swells
// and fine ripples and never visibly repeats. See water/spectrum.hlsl,
// water/fft.hlsl and water/assemble.hlsl for how the tiles are made.
//
// Each cascade provides two textures, with mip chains:
//   displacement  xyz = how far the water at a point has moved, w = how much
//                 the surface is sheared horizontally
//   derivatives   xy = surface slope, zw = how much the surface is stretched
//                 or squeezed horizontally along x and z (sharpens crests)
//
// and one more texture, tiled like the largest cascade, holds the foam left
// by breaking crests (see water/foam.hlsl).
//
// Waves too small for whatever is sampling them (a coarse vertex grid, a
// distant pixel) are filtered out by the mip chain. They still matter to
// shading, because a surface covered in ripples you cannot see is a rougher
// mirror, so their strength is returned as a slope variance.
#ifndef TARN_WATER_OCEAN_COMMON_HLSL
#define TARN_WATER_OCEAN_COMMON_HLSL

#include "core/frame.hlsl"

static const uint OCEAN_CASCADES = 3;

// Mirrors `CascadeConstants` in crates/tarn_render/src/ocean.rs.
struct OceanCascade
{
    float length;         // tile size in meters
    float texel;          // meters per texel at mip 0
    float slope_variance; // slope variance of all the waves in this cascade
    float k_max;          // its highest wave number (radians per meter)
    float octaves;        // how many octaves of wavelength it spans
    float mips;           // mip levels in its textures
    uint displacement;    // Texture2D<float4>
    uint derivatives;     // Texture2D<float4>
};

// Mirrors `OceanConstants` in crates/tarn_render/src/ocean.rs.
struct OceanConstants
{
    OceanCascade cascades[OCEAN_CASCADES];
    float sea_level;       // meters
    float ripple_variance; // slope variance of ripples too small to simulate
    uint foam;             // Texture2D<float>, tiled like the first cascade
    float foam_mips;       // mip levels in it
    float grid_cell;       // size in meters of the finest cells of the surface mesh
    float grid_cells;      // cells along one side of each level of the mesh
    float grid_levels;     // number of levels
    float choppiness;
};

struct OceanSurface
{
    float2 slope;   // d(height)/dx, d(height)/dz
    float foam;     // 0..1
    float variance; // slope variance of the waves the lookup filtered out
};

// How much of a cascade survives being sampled at mip level `lod`. Its
// coarsest mip is nearly flat; fading out there hides the last trace of the
// tile's repetition.
float ocean_cascade_weight(OceanCascade cascade, float lod)
{
    return saturate(cascade.mips - 1.0 - lod);
}

// The fraction of a cascade's slope variance carried by waves shorter than
// a footprint of `footprint` meters can show. Slope variance is spread
// about evenly over octaves of wavelength.
float ocean_filtered_fraction(OceanCascade cascade, float footprint)
{
    return saturate(log2(max(cascade.k_max * footprint / PI, 1e-6)) / cascade.octaves);
}

// How far the water that rests at `xz` has moved, for a mesh whose vertices
// are `footprint` meters apart there.
float3 sample_ocean_displacement(OceanConstants ocean, float2 xz, float footprint)
{
    float3 displacement = 0.0;
    for (uint i = 0; i < OCEAN_CASCADES; i++)
    {
        OceanCascade cascade = ocean.cascades[i];
        float lod = log2(max(footprint / cascade.texel, 1.0));
        float weight = ocean_cascade_weight(cascade, lod);
        if (weight <= 0.0)
            continue;
        Texture2D<float4> tile = ResourceDescriptorHeap[cascade.displacement];
        displacement += tile.SampleLevel(g_linear_wrap, xz / cascade.length, lod).xyz * weight;
    }
    return displacement;
}

// The shape of the surface where the water that rests at `xz` is, for a
// pixel. `dx` and `dy` are how much `xz` changes to the next pixel right
// and down.
OceanSurface sample_ocean_surface(OceanConstants ocean, float2 xz, float2 dx, float2 dy)
{
    OceanSurface surface;
    surface.slope = 0.0;
    surface.foam = 0.0;
    surface.variance = ocean.ripple_variance;
    float2 stretch = 1.0;
    // The filtering below is anisotropic, so what it removes lies between
    // what the pixel's long and short sides would.
    float footprint = sqrt(max(length(dx), length(dy)) * max(min(length(dx), length(dy)), 1e-4));
    for (uint i = 0; i < OCEAN_CASCADES; i++)
    {
        OceanCascade cascade = ocean.cascades[i];
        float lod = log2(max(footprint / cascade.texel, 1.0));
        float weight = ocean_cascade_weight(cascade, lod);
        surface.variance += cascade.slope_variance * lerp(1.0, ocean_filtered_fraction(cascade, footprint), weight);
        if (weight <= 0.0)
            continue;
        Texture2D<float4> derivatives = ResourceDescriptorHeap[cascade.derivatives];
        float2 uv = xz / cascade.length;
        float2 uv_dx = dx / cascade.length;
        float2 uv_dy = dy / cascade.length;
        float4 d = derivatives.SampleGrad(g_aniso_wrap, uv, uv_dx, uv_dy);
        surface.slope += d.xy * weight;
        stretch += d.zw * weight;
    }
    // Horizontal motion squeezes the surface together at crests, which
    // steepens the slope there.
    surface.slope /= max(stretch, 0.25);

    Texture2D<float> foam = ResourceDescriptorHeap[ocean.foam];
    float foam_length = ocean.cascades[0].length;
    surface.foam = saturate(foam.SampleGrad(g_aniso_wrap, xz / foam_length, dx / foam_length, dy / foam_length));
    return surface;
}

#endif
