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
// The three noisy signals are written "demodulated" (without the surface's
// own albedo) so the denoiser can blur lighting without blurring texture
// detail. lighting/composite.hlsl multiplies the albedo back in.
#include "geometry/gbuffer_output.hlsl"
#include "lighting/shade_hit.hlsl"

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
    uint p_pad0;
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

// Radiance arriving at `origin` from `direction`, and the distance to the
// first surface in that direction.
float3 trace_radiance(float3 origin, float3 direction, inout Rng rng, out float distance)
{
    float3 radiance = 0.0;
    // The fraction of the light found from here on that reaches `origin`.
    float3 throughput = 1.0;
    distance = 1.0e6;
    for (uint bounce = 0; bounce < max(p_bounces, 1); bounce++)
    {
        HitInfo hit = trace_ray(origin, direction, 0.0, 1.0e6);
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
        radiance += throughput * (surface.emissive + shade_sun(surface, view, rng));
        float n_dot_v = max(dot(surface.normal, view), 1e-4);
        float3 lobe = specular_albedo_estimate(surface.f0, surface.roughness, n_dot_v);

        if (bounce + 1 >= p_bounces)
        {
            // The path ends here. Light that bounced before reaching this
            // point is looked up instead of traced, and the sky in the
            // mirror direction stands in for reflections so that metals do
            // not turn black.
            radiance += throughput * surface.diffuse_albedo * bounced_light(surface);
            radiance += throughput * lobe * sky_radiance(reflect(direction, surface.normal));
            break;
        }

        // Carry on along one of the two lobes, chosen in proportion to how
        // much light each reflects. (The same steps as the reference path
        // tracer: see reference/path_trace.hlsl.)
        float specular_weight = luminance(lobe);
        float diffuse_weight = luminance(surface.diffuse_albedo);
        float p_specular = clamp(specular_weight / max(specular_weight + diffuse_weight, 1e-6), 0.1, 0.9);
        float3 tangent, bitangent;
        orthonormal_basis(surface.normal, tangent, bitangent);
        float3 next;
        if (rng_next(rng) < p_specular)
        {
            float a = pow2(surface.roughness);
            float3 local_view = float3(dot(view, tangent), dot(view, bitangent), dot(view, surface.normal));
            float3 h = sample_ggx_vndf(local_view, a, rng_next2(rng));
            float3 local_next = reflect(-local_view, h);
            if (local_next.z <= 0.0)
                break;
            next = tangent * local_next.x + bitangent * local_next.y + surface.normal * local_next.z;
            throughput *= fresnel_schlick(surface.f0, saturate(dot(local_view, h))) * ggx_g1(local_next.z, a) / p_specular;
        }
        else
        {
            float3 local_next = sample_cosine_hemisphere(rng_next2(rng));
            next = tangent * local_next.x + bitangent * local_next.y + surface.normal * local_next.z;
            float3 h = normalize(view + next);
            throughput *= surface.diffuse_albedo * (1.0 - fresnel_schlick(surface.f0, saturate(dot(view, h)))) / (1.0 - p_specular);
        }
        if (dot(next, surface.geometric_normal) <= 0.0)
            break;
        // Russian roulette: stop dim paths at random, boosting the survivors
        // so the average is unchanged. In real time every ray counts, so it
        // starts at the first bounce.
        float survive = clamp(max3(throughput), 0.1, 1.0);
        if (rng_next(rng) > survive)
            break;
        throughput /= survive;
        origin = offset_ray_origin(surface.position, surface.geometric_normal);
        direction = next;
    }
    return radiance;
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

    Surface surface;
    float depth;
    if (!load_gbuffer(p_gbuffer, pixel, surface, depth))
    {
        out_visibility[pixel] = 1.0;
        out_diffuse[pixel] = 0.0;
        out_specular[pixel] = 0.0;
        return;
    }

    Rng rng = rng_init(pixel, g_frame.frame_index);
    float3 view = normalize(g_frame.camera_position.xyz - surface.position);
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
    float3 diffuse = trace_radiance(origin, diffuse_direction, rng, diffuse_distance);
    // A single very bright sample ("firefly") would take the denoiser many
    // frames to average away; capping exposed values trades a little energy
    // for a stable image.
    static const float FIREFLY_LIMIT = 24.0;
    diffuse = min(expose(diffuse), FIREFLY_LIMIT);
    out_diffuse[pixel] = float4(diffuse, diffuse_distance);

    // Indirect specular. Very rough surfaces reflect so broadly that the
    // diffuse ray is a fair stand-in, which saves a ray.
    float4 specular = float4(diffuse, diffuse_distance);
    if (surface.roughness < 0.65)
    {
        float a = pow2(surface.roughness);
        float3 local_view = float3(dot(view, tangent), dot(view, bitangent), dot(view, surface.normal));
        float3 h = sample_ggx_vndf(local_view, a, rng_next2(rng));
        float3 local_next = reflect(-local_view, h);
        specular = 0.0;
        if (local_next.z > 0.0)
        {
            float3 direction = tangent * local_next.x + bitangent * local_next.y + surface.normal * local_next.z;
            float distance;
            float3 radiance = trace_radiance(origin, direction, rng, distance);
            // The estimator's weight is F * G1; dividing by the lobe's overall
            // albedo demodulates it.
            float3 weight = fresnel_schlick(surface.f0, saturate(dot(local_view, h))) * ggx_g1(local_next.z, a);
            float3 albedo = specular_albedo_estimate(surface.f0, surface.roughness, max(local_view.z, 1e-4));
            specular = float4(min(expose(radiance * weight / max(albedo, 1e-4)), FIREFLY_LIMIT), distance);
        }
    }
    out_specular[pixel] = specular;
}
