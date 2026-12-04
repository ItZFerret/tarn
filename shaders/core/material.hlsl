// Turns a material table entry plus interpolated vertex data into a Surface.
//
// Define MATERIAL_IMPLICIT_LOD before including this file in pixel shaders so
// textures are filtered with screen-space derivatives; everything else (ray
// hits, compute) passes an explicit mip level.
#ifndef TARN_CORE_MATERIAL_HLSL
#define TARN_CORE_MATERIAL_HLSL

#include "core/scene.hlsl"
#include "core/brdf.hlsl"
#include "core/climate.hlsl"
#include "terrain/terrain_material.hlsl"

float4 sample_material_texture(uint index, float2 uv, float lod)
{
    Texture2D<float4> texture = ResourceDescriptorHeap[NonUniformResourceIndex(index)];
#ifdef MATERIAL_IMPLICIT_LOD
    return texture.SampleBias(g_aniso_wrap, uv, lod);
#else
    return texture.SampleLevel(g_linear_wrap, uv, lod);
#endif
}

// A tangent-space normal from a normal map texel. Two-channel (BC5) maps
// store only X and Y and read 0 in blue, which no three-channel map does
// (a tangent-space normal never points below the surface, so its blue is at
// least 0.5): for those, Z is rebuilt from the unit length.
float3 decode_tangent_normal(float3 texel)
{
    float2 xy = texel.xy * 2.0 - 1.0;
    if (texel.z < 0.25)
        return float3(xy, sqrt(saturate(1.0 - dot(xy, xy))));
    return texel * 2.0 - 1.0;
}

// `lod` is a mip bias with implicit LOD and an absolute mip level otherwise.
Surface evaluate_material(MaterialInfo material, float3 position, float3 geometric_normal,
                          float3 normal, float4 tangent, float2 uv, float lod)
{
    if ((material.flags & MATERIAL_TERRAIN) != 0)
        return evaluate_terrain(position, normal, geometric_normal);

    uv *= material.uv_scale;
    float4 base = material.base_color * sample_material_texture(material.base_color_texture, uv, lod);
    float3 orm = sample_material_texture(material.orm_texture, uv, lod).rgb;
    float3 emissive = material.emissive * sample_material_texture(material.emissive_texture, uv, lod).rgb;
    float3 tangent_normal = decode_tangent_normal(sample_material_texture(material.normal_texture, uv, lod).xyz);

    float3 t = normalize(tangent.xyz - normal * dot(normal, tangent.xyz));
    float3 b = cross(normal, t) * tangent.w;
    float3 shading_normal = normalize(tangent_normal.x * t + tangent_normal.y * b + tangent_normal.z * normal);

    float roughness = saturate(material.roughness * orm.g);
    float metallic = saturate(material.metallic * orm.b);
    float3 color = base.rgb;

    // The seasons and the weather.
    bool foliage = (material.flags & (MATERIAL_EVERGREEN | MATERIAL_DECIDUOUS)) != 0;
    if (foliage)
        color = seasonal_foliage(color, material.flags, value_noise(position.xz / 7.0));
    float snow = snow_cover(position.y - g_frame.ocean.x, shading_normal.y, value_noise(position.xz / 23.0));
    // (Leaves shed most of the water that lands on them.)
    float wet = g_frame.weather.z * (1.0 - snow) * (foliage ? 0.5 : 1.0);
    wet_surface(color, roughness, foliage ? 1.0 : 1.0 - metallic, wet);
    if (snow > 0.0)
    {
        color = lerp(color, SNOW_ALBEDO, snow);
        roughness = lerp(roughness, SNOW_ROUGHNESS, snow);
        metallic *= 1.0 - snow;
        shading_normal = normalize(lerp(shading_normal, normal, snow * 0.7));
    }

    Surface s;
    s.position = position;
    s.normal = shading_normal;
    s.geometric_normal = geometric_normal;
    s.diffuse_albedo = color * (1.0 - metallic);
    s.f0 = lerp(0.04, color, metallic);
    s.roughness = max(roughness, MIN_ROUGHNESS);
    s.emissive = emissive;
    s.opacity = base.a;
    return s;
}

#endif
