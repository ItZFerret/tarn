// A vertex shader that covers the screen with one triangle; draw 3 vertices.
#ifndef TARN_CORE_FULLSCREEN_HLSL
#define TARN_CORE_FULLSCREEN_HLSL

struct FullscreenVertex
{
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

FullscreenVertex vs_main(uint vertex_id : SV_VertexID)
{
    FullscreenVertex output;
    output.uv = float2((vertex_id << 1) & 2, vertex_id & 2);
    output.position = float4(output.uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return output;
}

#endif
