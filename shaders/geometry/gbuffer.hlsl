// Rasterizes mesh instances into the G-buffer.
//
// Root constants: g_root0 = bindless index of the draw list (a buffer of
// instance indices), g_root1 = offset of this draw's first entry in it,
// g_root2 = index of the mesh to draw. (An instance records a mesh too, but
// that is the one rays see; the draw may use another level of detail.)
#define MATERIAL_IMPLICIT_LOD 1
#include "core/material.hlsl"
#include "geometry/gbuffer_output.hlsl"

struct VsOut
{
    float4 position : SV_Position;
    float3 world : WORLD;
    float3 normal : NORMAL;
    float4 tangent : TANGENT;
    float2 uv : TEXCOORD0;
    float4 clip : CLIP;
    float4 prev_clip : PREVCLIP;
    nointerpolation uint material : MATERIAL;
};

VsOut vs_main(uint vertex_id : SV_VertexID, uint instance_id : SV_InstanceID)
{
    StructuredBuffer<uint> draw_list = ResourceDescriptorHeap[g_root0];
    InstanceInfo instance = load_instance(draw_list[g_root1 + instance_id]);
    MeshInfo mesh = load_mesh(g_root2);
    Vertex vertex = load_vertex(mesh, vertex_id);

    VsOut output;
    output.world = transform_point(instance.world0, instance.world1, instance.world2, vertex.position);
    float3 prev_world = transform_point(instance.prev_world0, instance.prev_world1, instance.prev_world2, vertex.position);
    output.normal = transform_direction(instance.world0, instance.world1, instance.world2, vertex.normal);
    output.tangent = float4(transform_direction(instance.world0, instance.world1, instance.world2, vertex.tangent.xyz), vertex.tangent.w);
    output.uv = vertex.uv;
    output.material = mesh.material != 0xffffffffu ? mesh.material : instance.material;
    // Plants move in the wind. (Rays see them standing still, which only
    // shows as their shadows not quite following.)
    MaterialInfo material = load_material(output.material);
    if ((material.flags & (MATERIAL_EVERGREEN | MATERIAL_DECIDUOUS)) != 0)
    {
        float3 root = float3(instance.world0.w, instance.world1.w, instance.world2.w);
        float3 prev_root = float3(instance.prev_world0.w, instance.prev_world1.w, instance.prev_world2.w);
        output.world += foliage_sway(output.world, root, g_frame.time);
        prev_world += foliage_sway(prev_world, prev_root, g_frame.time - g_frame.delta_time);
    }
    output.position = mul(g_frame.view_proj, float4(output.world, 1.0));
    output.clip = mul(g_frame.view_proj_no_jitter, float4(output.world, 1.0));
    output.prev_clip = mul(g_frame.prev_view_proj_no_jitter, float4(prev_world, 1.0));
    return output;
}

GBufferOutput ps_main(VsOut input, bool front_face : SV_IsFrontFace)
{
    MaterialInfo material = load_material(input.material);
    float3 normal = normalize(input.normal) * (front_face ? 1.0 : -1.0);
    // Screen-space derivatives give the true (unsmoothed) surface normal.
    float3 geometric_normal = normalize(cross(ddy(input.world), ddx(input.world)));
    Surface surface = evaluate_material(material, input.world, geometric_normal, normal, input.tangent, input.uv, g_frame.mip_bias);
    if ((material.flags & MATERIAL_ALPHA_TEST) != 0 && surface.opacity < material.alpha_cutoff)
        discard;
    return encode_gbuffer(surface, input.clip, input.prev_clip, 0.0);
}
