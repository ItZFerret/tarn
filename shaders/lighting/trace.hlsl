// The real-time integrators' ray tracing pass. For every G-buffer pixel it
// traces, at one sample per pixel:
//
//   - a shadow ray toward the sun            -> visibility
//   - a cosine-weighted ray                  -> indirect diffuse radiance
//   - a ray through the specular lobe        -> indirect specular radiance
//
// What happens where those two rays land is the difference between the
// lighting modes. The hybrid mode stops there (p_bounces = 1): it lights the
// point with the sun and looks up the rest in last frame's result. The
// path-traced mode carries on, bouncing off surface after surface as the
// reference path tracer does, and only looks up the rest at the end of the
// path, where it matters least.
//
// With the radiance cache on (RenderSettings::radiance_cache), a path ends
// where it has spread out enough, or at the last bounce, and hands what it
// would have looked up there to the cache instead: it writes a query, and
// gi/radiance_cache_resolve.hlsl adds the cache's answer to the signals once
// the SDK has run. See gi/radiance_cache.hlsl.
//
// Water is not in the acceleration structure; rays find it the way the
// reference renderer's do (reference/water_path.hlsl) and end there.
//
// With checkerboard tracing (RenderSettings::checkerboard) only every other
// pixel is traced; lighting/checkerboard_fill.hlsl fills in the others.
//
// The three noisy signals are written "demodulated" (without the surface's
// own albedo) so the denoiser can blur lighting without blurring texture
// detail. lighting/composite.hlsl multiplies the albedo back in.
#include "geometry/gbuffer_output.hlsl"
#include "lighting/shade_hit.hlsl"
#include "reference/water_path.hlsl"
#include "gi/path.hlsl"
#include "gi/radiance_cache.hlsl"

cbuffer Pass : register(b2)
{
    GBufferIndices p_gbuffer;
    uint p_out_visibility; // RWTexture2D<float>
    uint p_out_diffuse;    // RWTexture2D<float4>, rgb exposed radiance, a = hit distance
    uint p_out_specular;   // RWTexture2D<float4>, rgb exposed radiance, a = hit distance
    uint p_prev_diffuse;   // Texture2D<float4>, last frame's denoised indirect diffuse
    uint p_prev_depth;     // Texture2D<float>, last frame's view depth
    uint p_has_history;
    uint p_bounces;        // surfaces a path visits after the one on screen, at least 1
    uint p_cache_diffuse;  // RWTexture2D<float4>, the diffuse path's cache query: rgb = weight, a = slot or -1
    uint p_cache_specular; // RWTexture2D<float4>, the same for the specular path
    uint p_checkerboard;   // 1: trace every other pixel (lighting/checkerboard_fill.hlsl fills the rest)
    uint p_pad1;
    uint p_pad2;
    RadianceCacheBindings p_cache;
};

// Light that had already bounced at least once before reaching this point.
// If the point was on screen last frame, last frame's result is reused, which
// makes every frame add one more bounce; otherwise sky light stands in.
float3 bounced_light(Surface surface)
{
    if (p_has_history != 0)
    {
        float4 clip = mul(g_frame.prev_view_proj_no_jitter, float4(surface.position, 1.0));
        float2 uv = ndc_to_uv(clip.xy / clip.w);
        if (clip.w > 0.0 && all(uv > 0.0) && all(uv < 1.0))
        {
            Texture2D<float> prev_depth = ResourceDescriptorHeap[p_prev_depth];
            Texture2D<float4> prev_diffuse = ResourceDescriptorHeap[p_prev_diffuse];
            float depth = prev_depth.SampleLevel(g_point_clamp, uv, 0.0);
            if (abs(depth - clip.w) < 0.05 * clip.w)
                return unexpose(prev_diffuse.SampleLevel(g_linear_clamp, uv, 0.0).rgb);
        }
    }
    return ambient_light(surface.normal);
}

// The estimate used where a path ends without the cache: light that bounced
// before reaching the point is looked up instead of traced, and the sky in
// the mirror direction stands in for reflections so that metals do not turn
// black.
float3 end_of_path_light(Surface surface, float3 direction, float3 lobe)
{
    return surface.diffuse_albedo * bounced_light(surface)
         + lobe * sky_radiance(reflect(direction, surface.normal));
}

// Where a path handed the rest of its light over to the radiance cache.
struct CacheHandover
{
    float3 weight; // what the cache's prediction must be multiplied by
    uint slot;     // the query's record, or INVALID_INDEX if there is none
};

// Radiance arriving at `origin` from `direction`, and the distance to the
// first surface in that direction. `pdf` is the density with which
// `direction` was picked and `spread_limit` the camera_spread() of the
// surface it leaves (times CACHE_SPREAD_THRESHOLD); together they decide
// where a path hands over to the radiance cache. The light the cache will
// add later is not included; `handover` says where to find it.
float3 trace_radiance(float3 origin, float3 direction, float pdf, float spread_limit, inout Rng rng, out float distance, out CacheHandover handover)
{
    handover.weight = 0.0;
    handover.slot = INVALID_INDEX;
    float3 radiance = 0.0;
    // The fraction of the light found from here on that reaches `origin`.
    float3 throughput = 1.0;
    // Summed segment_spread() of the path so far.
    float spread = 0.0;
    distance = 1.0e6;
    for (uint bounce = 0; bounce < max(p_bounces, 1); bounce++)
    {
        HitInfo hit = trace_ray(origin, direction, 0.0, 1.0e6);
        // Rivers, lakes and the sea are not in the acceleration structure;
        // a ray from above that meets them first ends there.
        if (above_water(origin))
        {
            // (A shorter, coarser search for rivers and lakes than the
            // reference's: real-time rays mostly need nearby water.)
            WaterHit water = find_water_within(origin, direction, hit.hit ? hit.t : 1.0e6, 20, 1200.0);
            if (water.found)
            {
                if (bounce == 0)
                    distance = water.t;
                radiance += throughput * water_seen_by_ray(origin + direction * water.t, direction, water.t, water.fresh);
                break;
            }
        }
        if (bounce == 0)
            distance = hit.t;
        if (!hit.hit)
        {
            radiance += throughput * sky_radiance(direction);
            break;
        }
        // Secondary hits are blurry by nature; a coarser mip is cheaper and less noisy.
        Surface surface = surface_from_hit(hit, direction, 2.0);
        float3 view = -direction;
        radiance += throughput * (surface.emissive + shade_direct(surface, view, rng));
        float n_dot_v = max(dot(surface.normal, view), 1e-4);
        float3 lobe = specular_albedo_estimate(surface.f0, surface.roughness, n_dot_v);
        bool last = bounce + 1 >= p_bounces;

        if (p_cache.enabled != 0)
        {
            // Hand over once the path is as blurry as the cache, or at the
            // last bounce. If the cache cannot take the query (the point is
            // outside its box, or it is full), the path carries on as if
            // there were no cache.
            spread += segment_spread(hit.t, pdf, abs(dot(view, surface.geometric_normal)));
            bool hand_over = last || spread * spread > spread_limit;
            uint slot = write_cache_query(p_cache, hand_over, surface, view);
            if (slot != INVALID_INDEX)
            {
                handover.slot = slot;
                handover.weight = throughput * cache_albedo(surface, view);
                break;
            }
        }

        if (last)
        {
            radiance += throughput * end_of_path_light(surface, direction, lobe);
            break;
        }

        // Carry on along one of the two lobes.
        PathBounce next = sample_bounce(surface, view, lobe, rng);
        if (!next.valid)
            break;
        throughput *= next.weight;
        // Russian roulette: stop dim paths at random, boosting the survivors
        // so the average is unchanged. In real time every ray counts, so it
        // starts at the first bounce.
        float survive = clamp(max3(throughput), 0.1, 1.0);
        if (rng_next(rng) > survive)
            break;
        throughput /= survive;
        pdf = next.pdf;
        origin = offset_ray_origin(surface.position, surface.geometric_normal);
        direction = next.direction;
    }
    return radiance;
}

// Records where a path's cache query went, for gi/radiance_cache_resolve.hlsl.
void store_handover(uint texture, uint2 pixel, CacheHandover handover)
{
    if (p_cache.enabled == 0)
        return;
    RWTexture2D<float4> output = ResourceDescriptorHeap[texture];
    // Slots stay below 2^24, so a float holds them exactly.
    output[pixel] = float4(handover.weight, handover.slot == INVALID_INDEX ? -1.0 : float(handover.slot));
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= uint2(g_frame.render_size.xy)))
        return;
    RWTexture2D<float> out_visibility = ResourceDescriptorHeap[p_out_visibility];
    RWTexture2D<float4> out_diffuse = ResourceDescriptorHeap[p_out_diffuse];
    RWTexture2D<float4> out_specular = ResourceDescriptorHeap[p_out_specular];

    CacheHandover no_handover;
    no_handover.weight = 0.0;
    no_handover.slot = INVALID_INDEX;

    Surface surface;
    float depth;
    if (!load_gbuffer(p_gbuffer, pixel, surface, depth))
    {
        out_visibility[pixel] = 1.0;
        out_diffuse[pixel] = 0.0;
        out_specular[pixel] = 0.0;
        store_handover(p_cache_diffuse, pixel, no_handover);
        store_handover(p_cache_specular, pixel, no_handover);
        return;
    }

    // Checkerboard tracing: every other pixel, alternating each frame.
    if (p_checkerboard != 0 && ((pixel.x + pixel.y + g_frame.frame_index) & 1) != 0)
        return;

    Rng rng = rng_init(pixel, g_frame.frame_index);
    float3 to_camera = g_frame.camera_position.xyz - surface.position;
    float3 view = normalize(to_camera);
    float spread_limit = camera_spread(length(to_camera), dot(view, surface.normal)) * CACHE_SPREAD_THRESHOLD;
    float3 origin = offset_ray_origin(surface.position, surface.normal);
    float3 tangent, bitangent;
    orthonormal_basis(surface.normal, tangent, bitangent);

    // Sun visibility. Surfaces facing away are unlit anyway; calling them
    // "visible" keeps the denoiser from dragging darkness across the terminator.
    float3 to_sun = sample_sun_direction(rng_next2(rng));
    float visibility = 1.0;
    if (dot(surface.normal, to_sun) > 0.0)
        visibility = trace_visibility(origin, to_sun, 0.0, 1.0e6) ? 1.0 : 0.0;
    out_visibility[pixel] = visibility;

    // Indirect diffuse.
    float3 local = sample_cosine_hemisphere(rng_next2(rng));
    float3 diffuse_direction = tangent * local.x + bitangent * local.y + surface.normal * local.z;
    float diffuse_distance;
    CacheHandover diffuse_handover;
    float3 diffuse = trace_radiance(origin, diffuse_direction, local.z * INV_PI, spread_limit, rng, diffuse_distance, diffuse_handover);
    diffuse = min(expose(diffuse), FIREFLY_LIMIT);
    out_diffuse[pixel] = float4(diffuse, diffuse_distance);
    store_handover(p_cache_diffuse, pixel, diffuse_handover);

    // Indirect specular. Very rough surfaces reflect so broadly that the
    // diffuse ray is a fair stand-in, which saves a ray.
    float4 specular = float4(diffuse, diffuse_distance);
    CacheHandover specular_handover = diffuse_handover;
    if (surface.roughness < 0.65)
    {
        float a = pow2(surface.roughness);
        float3 local_view = float3(dot(view, tangent), dot(view, bitangent), dot(view, surface.normal));
        float3 h = sample_ggx_vndf(local_view, a, rng_next2(rng));
        float3 local_next = reflect(-local_view, h);
        specular = 0.0;
        specular_handover = no_handover;
        if (local_next.z > 0.0)
        {
            float3 direction = tangent * local_next.x + bitangent * local_next.y + surface.normal * local_next.z;
            float n_dot_v = max(local_view.z, 1e-4);
            float pdf = ggx_d(h.z, max(a, 1e-4)) * ggx_g1(n_dot_v, a) / (4.0 * n_dot_v);
            float distance;
            float3 radiance = trace_radiance(origin, direction, pdf, spread_limit, rng, distance, specular_handover);
            // The estimator's weight is F * G1; dividing by the lobe's overall
            // albedo demodulates it.
            float3 weight = fresnel_schlick(surface.f0, saturate(dot(local_view, h))) * ggx_g1(local_next.z, a);
            float3 albedo = specular_albedo_estimate(surface.f0, surface.roughness, n_dot_v);
            float3 demodulate = weight / max(albedo, 1e-4);
            specular = float4(min(expose(radiance * demodulate), FIREFLY_LIMIT), distance);
            // The cache's answer is already exposed.
            specular_handover.weight *= demodulate;
        }
    }
    out_specular[pixel] = specular;
    store_handover(p_cache_specular, pixel, specular_handover);
}
