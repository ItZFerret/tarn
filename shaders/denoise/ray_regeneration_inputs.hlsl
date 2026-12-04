// Prepares the inputs AMD FSR Ray Regeneration needs that the G-buffer and
// the trace pass do not already provide in the right form:
//
//   - signed linear depth: view-space z, negative in front of the camera
//     (Tarn's view space is right-handed, looking down -z)
//   - normals, roughness and material type: the G-buffer's normal_roughness
//     copied to RGB10A2, a format the SDK knows (it has no RGBA16 UNORM);
//     the 2-bit alpha holds the four material types exactly
//   - diffuse and specular albedo: exactly what lighting/composite.hlsl
//     multiplies the denoised light by, stored as their square roots (the
//     SDK's default encoding, which spends the 8 bits where the eye cares)
//   - sun visibility as a hit distance: the trace pass stores 0 or 1, but
//     the denoiser wants to know how far away the occluder was, to judge
//     how soft the shadow should be. The same shadow ray is traced again
//     (same random numbers as lighting/trace.hlsl, so the same direction),
//     this time asking for the distance. 65504, the largest 16-bit float,
//     means nothing was hit.
//
// It also clamps the hit distance in the alpha of the indirect signals to
// 16-bit range (misses are stored as a million meters), and writes this
// frame's view depth for the trace pass to reuse next frame, as the
// built-in denoiser's temporal pass otherwise does.
#include "geometry/gbuffer_output.hlsl"
#include "lighting/shade_hit.hlsl"

cbuffer Pass : register(b2)
{
    GBufferIndices p_gbuffer;
    uint p_visibility;          // RWTexture2D<float>: 0 or 1 in, hit distance out
    uint p_diffuse;             // RWTexture2D<float4>: a = hit distance, clamped in place
    uint p_specular;            // RWTexture2D<float4>: a = hit distance, clamped in place
    uint p_out_linear_depth;    // RWTexture2D<float>
    uint p_out_view_depth;      // RWTexture2D<float>, positive, for the trace pass next frame
    uint p_out_diffuse_albedo;  // RWTexture2D<float4>, sqrt-encoded
    uint p_out_specular_albedo; // RWTexture2D<float4>, sqrt-encoded
    uint p_out_normals;         // RWTexture2D<float4>, RGB10A2: the G-buffer's normal_roughness
};

// "Nothing in the way" for the dominant light signal.
static const float UNOCCLUDED = 65504.0;
// Longest hit distance passed on; anything further is as good as unoccluded
// and must stay below UNOCCLUDED.
static const float MAX_HIT_DISTANCE = 60000.0;
// Linear depth written for sky pixels: beyond the depth bounds the dispatch
// is given, so the denoiser passes them through.
static const float SKY_DEPTH = 65000.0;

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= uint2(g_frame.render_size.xy)))
        return;
    RWTexture2D<float> visibility = ResourceDescriptorHeap[p_visibility];
    RWTexture2D<float4> diffuse = ResourceDescriptorHeap[p_diffuse];
    RWTexture2D<float4> specular = ResourceDescriptorHeap[p_specular];
    RWTexture2D<float> out_linear_depth = ResourceDescriptorHeap[p_out_linear_depth];
    RWTexture2D<float> out_view_depth = ResourceDescriptorHeap[p_out_view_depth];
    RWTexture2D<float4> out_diffuse_albedo = ResourceDescriptorHeap[p_out_diffuse_albedo];
    RWTexture2D<float4> out_specular_albedo = ResourceDescriptorHeap[p_out_specular_albedo];
    RWTexture2D<float4> out_normals = ResourceDescriptorHeap[p_out_normals];
    Texture2D<float4> normal_roughness = ResourceDescriptorHeap[p_gbuffer.normal_roughness];
    out_normals[pixel] = normal_roughness[pixel];

    float4 diffuse_signal = diffuse[pixel];
    float4 specular_signal = specular[pixel];
    diffuse[pixel] = float4(diffuse_signal.rgb, min(diffuse_signal.a, MAX_HIT_DISTANCE));
    specular[pixel] = float4(specular_signal.rgb, min(specular_signal.a, MAX_HIT_DISTANCE));

    Surface surface;
    float depth;
    if (!load_gbuffer(p_gbuffer, pixel, surface, depth))
    {
        visibility[pixel] = UNOCCLUDED;
        out_linear_depth[pixel] = -SKY_DEPTH;
        out_view_depth[pixel] = 1.0e9;
        out_diffuse_albedo[pixel] = 0.0;
        out_specular_albedo[pixel] = 0.0;
        return;
    }

    float view_depth = linear_depth(depth);
    out_linear_depth[pixel] = -view_depth;
    out_view_depth[pixel] = view_depth;

    float3 view = normalize(g_frame.camera_position.xyz - surface.position);
    float3 specular_albedo = specular_albedo_estimate(surface.f0, surface.roughness, max(dot(surface.normal, view), 1e-4));
    float3 diffuse_albedo = surface.diffuse_albedo * (1.0 - specular_albedo);
    out_diffuse_albedo[pixel] = float4(sqrt(saturate(diffuse_albedo)), 1.0);
    out_specular_albedo[pixel] = float4(sqrt(saturate(specular_albedo)), 1.0);

    // The shadow ray of lighting/trace.hlsl: same seed, first two numbers.
    Rng rng = rng_init(pixel, g_frame.frame_index);
    float3 to_sun = sample_sun_direction(rng_next2(rng));
    float hit_distance = UNOCCLUDED;
    if (dot(surface.normal, to_sun) > 0.0)
    {
        float3 origin = offset_ray_origin(surface.position, surface.normal);
        HitInfo hit = trace_ray(origin, to_sun, 0.0, 1.0e6);
        if (hit.hit)
            hit_distance = min(hit.t, MAX_HIT_DISTANCE);
    }
    visibility[pixel] = hit_distance;
}
