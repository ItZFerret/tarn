// Adds the radiance cache's answers to the trace pass's noisy signals: for
// each of a pixel's two paths that handed over to the cache, the predicted
// light times the weight the path stored with its query. See
// gi/radiance_cache.hlsl and lighting/trace.hlsl.
#include "core/frame.hlsl"
#include "gi/path.hlsl"
#include "gi/radiance_cache.hlsl"

cbuffer Pass : register(b2)
{
    uint p_diffuse;          // RWTexture2D<float4>, noisy indirect diffuse (exposed, demodulated)
    uint p_specular;         // RWTexture2D<float4>, noisy indirect specular
    uint p_cache_diffuse;    // Texture2D<float4>, rgb = weight, a = query slot or -1
    uint p_cache_specular;   // Texture2D<float4>
    uint p_predictions;      // Texture2D<uint>, the SDK's answers (staging layout)
    uint p_max_queries;
    uint p_pad0;
    uint p_pad1;
};

// The light the cache predicts for one path, already weighted.
float3 cached_light(uint handover_texture, uint2 pixel)
{
    Texture2D<float4> handovers = ResourceDescriptorHeap[handover_texture];
    float4 handover = handovers[pixel];
    if (handover.a < 0.0 || handover.a >= float(p_max_queries))
        return 0.0;
    Texture2D<uint> predictions = ResourceDescriptorHeap[p_predictions];
    float3 prediction = read_cache_output(predictions, uint(handover.a));
    // A network still settling can answer with anything; keep what is
    // added finite and non-negative.
    if (any(isnan(prediction)) || any(isinf(prediction)))
        return 0.0;
    return handover.rgb * clamp(prediction, 0.0, CACHE_TARGET_LIMIT);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= uint2(g_frame.render_size.xy)))
        return;
    RWTexture2D<float4> diffuse = ResourceDescriptorHeap[p_diffuse];
    RWTexture2D<float4> specular = ResourceDescriptorHeap[p_specular];
    // The trace pass capped each signal at FIREFLY_LIMIT; capping the sum
    // again gives the same result as capping once after adding.
    float4 d = diffuse[pixel];
    d.rgb = min(d.rgb + cached_light(p_cache_diffuse, pixel), FIREFLY_LIMIT);
    diffuse[pixel] = d;
    float4 s = specular[pixel];
    s.rgb = min(s.rgb + cached_light(p_cache_specular, pixel), FIREFLY_LIMIT);
    specular[pixel] = s;
}
