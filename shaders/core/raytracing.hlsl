// Ray tracing against the scene with inline ray queries, and turning a hit
// back into a Surface with the same material code rasterization uses.
#ifndef TARN_CORE_RAYTRACING_HLSL
#define TARN_CORE_RAYTRACING_HLSL

#include "core/material.hlsl"

struct HitInfo
{
    bool hit;
    float t;
    uint instance;
    uint primitive;
    float2 barycentrics;
};

float3 barycentric_weights(float2 barycentrics)
{
    return float3(1.0 - barycentrics.x - barycentrics.y, barycentrics.x, barycentrics.y);
}

uint3 load_triangle_indices(MeshInfo mesh, uint primitive)
{
    ByteAddressBuffer indices = ResourceDescriptorHeap[NonUniformResourceIndex(mesh.index_buffer)];
    return indices.Load3(primitive * 12);
}

// Whether an alpha-tested candidate hit is solid at this point.
bool alpha_test(uint instance_index, uint primitive, float2 barycentrics)
{
    InstanceInfo instance = load_instance(instance_index);
    MaterialInfo material = load_material(instance.material);
    if ((material.flags & MATERIAL_ALPHA_TEST) == 0)
        return true;
    MeshInfo mesh = load_mesh(instance.mesh);
    uint3 i = load_triangle_indices(mesh, primitive);
    float3 w = barycentric_weights(barycentrics);
    float2 uv = load_vertex(mesh, i.x).uv * w.x + load_vertex(mesh, i.y).uv * w.y + load_vertex(mesh, i.z).uv * w.z;
    float alpha = material.base_color.a * sample_material_texture(material.base_color_texture, uv * material.uv_scale, 1.0).a;
    return alpha >= material.alpha_cutoff;
}

RayDesc make_ray(float3 origin, float3 direction, float t_min, float t_max)
{
    RayDesc ray;
    ray.Origin = origin;
    ray.Direction = direction;
    ray.TMin = t_min;
    ray.TMax = t_max;
    return ray;
}

// Finds the nearest surface along a ray, among the instances `g_ray_mask`
// selects.
HitInfo trace_ray(float3 origin, float3 direction, float t_min, float t_max)
{
    RaytracingAccelerationStructure scene = ResourceDescriptorHeap[g_frame.tlas];
    RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> query;
    query.TraceRayInline(scene, RAY_FLAG_NONE, g_ray_mask, make_ray(origin, direction, t_min, t_max));
    while (query.Proceed())
    {
        if (query.CandidateType() == CANDIDATE_NON_OPAQUE_TRIANGLE &&
            alpha_test(query.CandidateInstanceID(), query.CandidatePrimitiveIndex(), query.CandidateTriangleBarycentrics()))
        {
            query.CommitNonOpaqueTriangleHit();
        }
    }
    HitInfo hit;
    hit.hit = query.CommittedStatus() == COMMITTED_TRIANGLE_HIT;
    hit.t = t_max;
    hit.instance = 0;
    hit.primitive = 0;
    hit.barycentrics = 0.0;
    if (hit.hit)
    {
        hit.t = query.CommittedRayT();
        hit.instance = query.CommittedInstanceID();
        hit.primitive = query.CommittedPrimitiveIndex();
        hit.barycentrics = query.CommittedTriangleBarycentrics();
    }
    return hit;
}

// True if nothing blocks the ray. Cheaper than trace_ray: stops at any hit.
bool trace_visibility(float3 origin, float3 direction, float t_min, float t_max)
{
    RaytracingAccelerationStructure scene = ResourceDescriptorHeap[g_frame.tlas];
    RayQuery<RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES | RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> query;
    query.TraceRayInline(scene, RAY_FLAG_NONE, g_ray_mask, make_ray(origin, direction, t_min, t_max));
    while (query.Proceed())
    {
        if (query.CandidateType() == CANDIDATE_NON_OPAQUE_TRIANGLE &&
            alpha_test(query.CandidateInstanceID(), query.CandidatePrimitiveIndex(), query.CandidateTriangleBarycentrics()))
        {
            query.CommitNonOpaqueTriangleHit();
        }
    }
    return query.CommittedStatus() != COMMITTED_TRIANGLE_HIT;
}

// Reconstructs the surface a ray hit. `lod` is the texture mip level to use
// (secondary rays have no screen-space derivatives).
Surface surface_from_hit(HitInfo hit, float3 ray_direction, float lod)
{
    InstanceInfo instance = load_instance(hit.instance);
    MeshInfo mesh = load_mesh(instance.mesh);
    MaterialInfo material = load_material(instance.material);
    uint3 i = load_triangle_indices(mesh, hit.primitive);
    Vertex v0 = load_vertex(mesh, i.x);
    Vertex v1 = load_vertex(mesh, i.y);
    Vertex v2 = load_vertex(mesh, i.z);
    float3 w = barycentric_weights(hit.barycentrics);

    float3 p0 = transform_point(instance.world0, instance.world1, instance.world2, v0.position);
    float3 p1 = transform_point(instance.world0, instance.world1, instance.world2, v1.position);
    float3 p2 = transform_point(instance.world0, instance.world1, instance.world2, v2.position);
    float3 position = p0 * w.x + p1 * w.y + p2 * w.z;
    float3 geometric_normal = normalize(cross(p1 - p0, p2 - p0));

    float3 normal = normalize(transform_direction(instance.world0, instance.world1, instance.world2,
                                                  v0.normal * w.x + v1.normal * w.y + v2.normal * w.z));
    float4 tangent = v0.tangent * w.x + v1.tangent * w.y + v2.tangent * w.z;
    tangent.xyz = transform_direction(instance.world0, instance.world1, instance.world2, tangent.xyz);
    float2 uv = v0.uv * w.x + v1.uv * w.y + v2.uv * w.z;

    // Rays that hit the back of a surface see it from the other side.
    if (dot(geometric_normal, ray_direction) > 0.0)
    {
        geometric_normal = -geometric_normal;
        normal = -normal;
    }
    return evaluate_material(material, position, geometric_normal, normal, tangent, uv, lod);
}

// Moves a ray origin off the surface it starts on, far enough to avoid
// hitting that surface again. The offset grows with distance from the origin
// because float precision shrinks.
float3 offset_ray_origin(float3 position, float3 normal)
{
    float scale = max(1.0, max3(abs(position))) * 2e-4 + 1e-3;
    return position + normal * scale;
}

#endif
