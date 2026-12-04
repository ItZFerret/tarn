// The G-buffer layout: what rasterization writes and what lighting reads.
//
// The targets are laid out to match the inputs AMD FSR expects, so they can be
// handed to the upscaler and the Ray Regeneration denoiser without conversion:
//
//   depth              D32F      reversed, infinite far
//   diffuse_albedo     RGBA8 sRGB
//   specular_albedo    RGBA8 sRGB   reflectance at normal incidence (F0)
//   normal_roughness   RGBA16     xy octahedral normal, z linear roughness, w material type / 3
//   motion             RGBA16F    xy = previous uv - current uv, z = previous - current view depth
//   emissive           R11G11B10F
#ifndef TARN_GEOMETRY_GBUFFER_OUTPUT_HLSL
#define TARN_GEOMETRY_GBUFFER_OUTPUT_HLSL

#include "core/frame.hlsl"
#include "core/brdf.hlsl"

struct GBufferOutput
{
    float4 diffuse_albedo : SV_Target0;
    float4 specular_albedo : SV_Target1;
    float4 normal_roughness : SV_Target2;
    float4 motion : SV_Target3;
    float4 emissive : SV_Target4;
};

// `clip` and `prev_clip` are the un-jittered clip-space positions of the
// surface point this frame and last frame.
GBufferOutput encode_gbuffer(Surface surface, float4 clip, float4 prev_clip, float material_type)
{
    GBufferOutput output;
    output.diffuse_albedo = float4(surface.diffuse_albedo, 1.0);
    output.specular_albedo = float4(surface.f0, 1.0);
    output.normal_roughness = float4(encode_octahedral(surface.normal), surface.roughness, material_type / 3.0);
    float2 uv = ndc_to_uv(clip.xy / clip.w);
    float2 prev_uv = ndc_to_uv(prev_clip.xy / prev_clip.w);
    output.motion = float4(prev_uv - uv, prev_clip.w - clip.w, 0.0);
    output.emissive = float4(surface.emissive, 0.0);
    return output;
}

// The G-buffer as seen by lighting passes: bindless indices of each target.
struct GBufferIndices
{
    uint depth;
    uint diffuse_albedo;
    uint specular_albedo;
    uint normal_roughness;
    uint motion;
    uint emissive;
    uint _pad0;
    uint _pad1;
};

// Reads a pixel of the G-buffer back into a Surface. Returns false for sky.
bool load_gbuffer(GBufferIndices gbuffer, uint2 pixel, out Surface surface, out float depth)
{
    Texture2D<float> depth_texture = ResourceDescriptorHeap[gbuffer.depth];
    Texture2D<float4> diffuse_texture = ResourceDescriptorHeap[gbuffer.diffuse_albedo];
    Texture2D<float4> specular_texture = ResourceDescriptorHeap[gbuffer.specular_albedo];
    Texture2D<float4> normal_texture = ResourceDescriptorHeap[gbuffer.normal_roughness];
    Texture2D<float4> emissive_texture = ResourceDescriptorHeap[gbuffer.emissive];

    depth = depth_texture[pixel];
    float4 normal_roughness = normal_texture[pixel];
    float2 uv = (pixel + 0.5) * g_frame.render_size.zw;
    surface.position = world_from_depth(uv, depth);
    surface.normal = decode_octahedral(normal_roughness.xy);
    surface.geometric_normal = surface.normal;
    surface.diffuse_albedo = diffuse_texture[pixel].rgb;
    surface.f0 = specular_texture[pixel].rgb;
    surface.roughness = max(normal_roughness.z, MIN_ROUGHNESS);
    surface.emissive = emissive_texture[pixel].rgb;
    surface.opacity = 1.0;
    return depth > 0.0;
}

#endif
