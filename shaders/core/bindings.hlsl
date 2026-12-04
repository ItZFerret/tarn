// The fixed binding layout shared by every Tarn shader.
//
// There are no per-shader resource declarations. Textures and buffers are
// reached by index through ResourceDescriptorHeap, and those indices arrive in
// one of three constant blocks:
//
//   b0  root constants   eight 32-bit values, cheap to change per draw
//   b1  frame constants  see core/frame.hlsl
//   b2  pass constants   declared by each shader as `cbuffer Pass : register(b2)`
//
// The Rust side of this contract is `tarn_rhi::pipeline::create_root_signature`.
//
// An index that can differ between neighboring pixels or threads (anything
// looked up per instance, mesh or material) must be wrapped in
// NonUniformResourceIndex(). Without it the GPU may assume the whole group
// uses one index and read the wrong resource.
#ifndef TARN_CORE_BINDINGS_HLSL
#define TARN_CORE_BINDINGS_HLSL

cbuffer RootConstants : register(b0)
{
    uint g_root0;
    uint g_root1;
    uint g_root2;
    uint g_root3;
    uint g_root4;
    uint g_root5;
    uint g_root6;
    uint g_root7;
};

SamplerState g_linear_clamp : register(s0);
SamplerState g_linear_wrap : register(s1);
SamplerState g_point_clamp : register(s2);
SamplerState g_point_wrap : register(s3);
SamplerState g_aniso_wrap : register(s4);
SamplerState g_aniso_clamp : register(s5);

// An index that refers to no resource.
static const uint INVALID_INDEX = 0xffffffff;

#endif
