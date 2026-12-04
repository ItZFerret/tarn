// Writes motion vectors for the sky.
//
// Geometry writes its own motion vectors into the G-buffer; pixels where
// nothing was drawn still move across the screen when the camera turns, and
// the upscaler needs to know how. This pass draws one triangle at the far
// plane with the depth test set to "equal", so it touches exactly the pixels
// that are still empty.
#include "core/frame.hlsl"
#include "core/fullscreen.hlsl"

float4 ps_main(FullscreenVertex input) : SV_Target0
{
    // The sky is infinitely far away: only the camera's rotation moves it.
    float3 direction = world_from_depth(input.uv, 0.5) - g_frame.camera_position.xyz;
    float4 clip = mul(g_frame.view_proj_no_jitter, float4(direction, 0.0));
    float4 prev_clip = mul(g_frame.prev_view_proj_no_jitter, float4(direction, 0.0));
    float2 uv = ndc_to_uv(clip.xy / clip.w);
    float2 prev_uv = ndc_to_uv(prev_clip.xy / max(prev_clip.w, 1e-6));
    return float4(prev_uv - uv, 0.0, 0.0);
}
