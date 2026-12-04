// Turns a material table entry plus interpolated vertex data into a Surface.
//
// Define MATERIAL_IMPLICIT_LOD before including this file in pixel shaders so
// textures are filtered with screen-space derivatives; everything else (ray
// hits, compute) passes an explicit mip level.
#ifndef TARN_CORE_MATERIAL_HLSL
#define TARN_CORE_MATERIAL_HLSL

#include "core/scene.hlsl"
#include "core/brdf.hlsl"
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
    float3 tangent_normal = sample_material_texture(material.normal_texture, uv, lod).xyz * 2.0 - 1.0;

    float3 t = normalize(tangent.xyz - normal * dot(normal, tangent.xyz));
    float3 b = cross(normal, t) * tangent.w;
    float3 shading_normal = normalize(tangent_normal.x * t + tangent_normal.y * b + tangent_normal.z * normal);

    float roughness = saturate(material.roughness * orm.g);
    float metallic = saturate(material.metallic * orm.b);

    Surface s;
    s.position = position;
    s.normal = shading_normal;
    s.geometric_normal = geometric_normal;
    s.diffuse_albedo = base.rgb * (1.0 - metallic);
    s.f0 = lerp(0.04, base.rgb, metallic);
    s.roughness = max(roughness, MIN_ROUGHNESS);
    s.emissive = emissive;
    s.opacity = base.a;
    return s;
}

#endif
