// The GPU scene tables. Mirrors the structs in crates/tarn_render/src/scene.rs.
#ifndef TARN_CORE_SCENE_HLSL
#define TARN_CORE_SCENE_HLSL

#include "core/frame.hlsl"

struct Vertex
{
    float3 position;
    float3 normal;
    float4 tangent; // xyz = tangent, w = bitangent sign
    float2 uv;
};

struct MeshInfo
{
    uint vertex_buffer; // StructuredBuffer<Vertex>
    uint index_buffer;  // Buffer<uint>
    uint index_count;
    uint material; // drawn with this material instead of the instance's, unless 0xffffffff
};

// Kinds of instance a ray can be told to see (TLAS instance masks). Mirrors
// `RAY_MASK_*` in crates/tarn_render/src/scene.rs.
static const uint RAY_MASK_LAND = 1;  // the ground of a landscape
static const uint RAY_MASK_PROPS = 2; // everything else
static const uint RAY_MASK_ALL = 0xff;
// What the rays traced from here on see. A shader narrows this to
// RAY_MASK_LAND for rays that are too coarse to resolve trees and rocks (a
// reflection of a far shore): they would only pick up noise from them. The
// terrain material then colors forest as a canopy seen from afar instead.
static uint g_ray_mask = RAY_MASK_ALL;

static const uint MATERIAL_ALPHA_TEST = 1;
static const uint MATERIAL_DOUBLE_SIDED = 2;
// The ground of a landscape: see terrain/terrain_material.hlsl.
static const uint MATERIAL_TERRAIN = 4;
// Foliage that follows the seasons: see apply_climate() in core/material.hlsl.
static const uint MATERIAL_EVERGREEN = 8;
static const uint MATERIAL_DECIDUOUS = 16;

struct MaterialInfo
{
    float4 base_color;
    float3 emissive;
    float roughness;
    float metallic;
    float alpha_cutoff;
    float uv_scale;
    uint flags;
    uint base_color_texture;
    uint normal_texture;
    uint orm_texture;
    uint emissive_texture;
};

struct InstanceInfo
{
    // Rows of the 3x4 object-to-world matrix, this frame and the previous one.
    float4 world0;
    float4 world1;
    float4 world2;
    float4 prev_world0;
    float4 prev_world1;
    float4 prev_world2;
    uint mesh;
    uint material;
    uint flags;
    uint _pad;
};

InstanceInfo load_instance(uint index)
{
    StructuredBuffer<InstanceInfo> instances = ResourceDescriptorHeap[g_frame.instance_buffer];
    return instances[index];
}

MeshInfo load_mesh(uint index)
{
    StructuredBuffer<MeshInfo> meshes = ResourceDescriptorHeap[g_frame.mesh_buffer];
    return meshes[index];
}

MaterialInfo load_material(uint index)
{
    StructuredBuffer<MaterialInfo> materials = ResourceDescriptorHeap[g_frame.material_buffer];
    return materials[index];
}

Vertex load_vertex(MeshInfo mesh, uint index)
{
    StructuredBuffer<Vertex> vertices = ResourceDescriptorHeap[NonUniformResourceIndex(mesh.vertex_buffer)];
    return vertices[index];
}

float3 transform_point(float4 row0, float4 row1, float4 row2, float3 p)
{
    float4 h = float4(p, 1.0);
    return float3(dot(row0, h), dot(row1, h), dot(row2, h));
}

// Transforms a direction by the upper 3x3. Exact for normals only under
// uniform scale, which is all Tarn's instances use.
float3 transform_direction(float4 row0, float4 row1, float4 row2, float3 d)
{
    return float3(dot(row0.xyz, d), dot(row1.xyz, d), dot(row2.xyz, d));
}

#endif
