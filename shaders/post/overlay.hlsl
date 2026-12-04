// Draws the overlay UI (egui's triangles) over the finished frame.
//
// egui hands over colors as sRGB-encoded values with premultiplied alpha
// and expects them blended as they are, in sRGB space; on an SDR back
// buffer that is what happens. On an HDR10 back buffer (compiled with
// OVERLAY_HDR) each color is decoded, shown at paper white and encoded with
// the PQ curve before blending.
//
// Root constants: g_root0 = vertex buffer (StructuredBuffer<OverlayVertex>),
// g_root1 = index of the mesh's first vertex in it, g_root2 = texture.
// The Rust side is crates/tarn_render/src/overlay.rs.
#include "core/bindings.hlsl"
#include "core/math.hlsl"

cbuffer Pass : register(b2)
{
    float2 p_screen;     // size of the target in egui's points
    float p_paper_white; // HDR: nits for white
    float p_pad;
};

// Mirrors `OverlayVertex` in crates/tarn_render/src/overlay.rs.
struct OverlayVertex
{
    float2 position; // points, from the top left
    float2 uv;
    uint color;      // sRGB RGBA8, premultiplied, red in the low byte
};

struct VsOut
{
    float4 position : SV_Position;
    float2 uv : UV;
    float4 color : COLOR;
};

VsOut vs_main(uint vertex_id : SV_VertexID)
{
    StructuredBuffer<OverlayVertex> vertices = ResourceDescriptorHeap[g_root0];
    OverlayVertex vertex = vertices[g_root1 + vertex_id];
    VsOut output;
    float2 ndc = vertex.position / p_screen * float2(2.0, -2.0) + float2(-1.0, 1.0);
    output.position = float4(ndc, 0.0, 1.0);
    output.uv = vertex.uv;
    uint c = vertex.color;
    output.color = float4(c & 0xff, (c >> 8) & 0xff, (c >> 16) & 0xff, c >> 24) / 255.0;
    return output;
}

float3 srgb_decode(float3 encoded)
{
    return select(encoded <= 0.04045, encoded / 12.92, pow((encoded + 0.055) / 1.055, 2.4));
}

float4 ps_main(VsOut input) : SV_Target0
{
    Texture2D<float4> texture = ResourceDescriptorHeap[g_root2];
    float4 color = input.color * texture.SampleLevel(g_linear_clamp, input.uv, 0.0);
#ifdef OVERLAY_HDR
    if (color.a <= 0.0)
        return 0.0;
    float3 linear_color = srgb_decode(saturate(color.rgb / color.a));
    static const float3x3 to_rec2020 = float3x3(
        0.627404, 0.329283, 0.043313,
        0.069097, 0.919540, 0.011362,
        0.016391, 0.088013, 0.895595);
    float3 nits = mul(to_rec2020, linear_color) * p_paper_white;
    float3 y = pow(saturate(nits / 10000.0), 0.1593017578125);
    float3 pq = pow((0.8359375 + 18.8515625 * y) / (1.0 + 18.6875 * y), 78.84375);
    return float4(pq * color.a, color.a);
#else
    return color;
#endif
}
