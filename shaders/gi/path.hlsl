// Steps shared by the real-time path tracers: the lighting/trace.hlsl paths
// that light the frame and the gi/radiance_cache_train.hlsl paths that teach
// the radiance cache. Sharing them keeps the two estimating the same thing.
#ifndef TARN_GI_PATH_HLSL
#define TARN_GI_PATH_HLSL

#include "core/brdf.hlsl"

// Exposed radiance above this is cut off before it is stored. A single very
// bright sample ("firefly") would take the denoiser many frames to average
// away; capping trades a little energy for a stable image.
static const float FIREFLY_LIMIT = 24.0;

// Where a path goes after a surface, and how that changes its throughput.
struct PathBounce
{
    float3 direction;
    // What the light found along `direction` must be multiplied by: the
    // BRDF times the cosine over the probability of picking `direction`.
    float3 weight;
    // Probability density of `direction` (per steradian), for estimating how
    // far the path has spread; see gi/radiance_cache.hlsl.
    float pdf;
    // False when the sampled direction points into the surface; the path
    // then ends without further light.
    bool valid;
};

// Picks the next direction off `surface` along one of its two lobes, chosen
// in proportion to how much light each reflects. `lobe` is the specular
// lobe's directional albedo toward `view`. (The same steps as the reference
// path tracer: see reference/path_trace.hlsl.)
PathBounce sample_bounce(Surface surface, float3 view, float3 lobe, inout Rng rng)
{
    PathBounce bounce;
    bounce.direction = surface.normal;
    bounce.weight = 0.0;
    bounce.pdf = 1.0;
    bounce.valid = false;

    float specular_weight = luminance(lobe);
    float diffuse_weight = luminance(surface.diffuse_albedo);
    float p_specular = clamp(specular_weight / max(specular_weight + diffuse_weight, 1e-6), 0.1, 0.9);
    float3 tangent, bitangent;
    orthonormal_basis(surface.normal, tangent, bitangent);
    float3 local_view = float3(dot(view, tangent), dot(view, bitangent), dot(view, surface.normal));
    float3 local_next;
    if (rng_next(rng) < p_specular)
    {
        float a = pow2(surface.roughness);
        float3 h = sample_ggx_vndf(local_view, a, rng_next2(rng));
        local_next = reflect(-local_view, h);
        if (local_next.z <= 0.0)
            return bounce;
        bounce.weight = fresnel_schlick(surface.f0, saturate(dot(local_view, h))) * ggx_g1(local_next.z, a) / p_specular;
        // The visible-normal density of h, converted to a density of
        // reflected directions.
        float n_dot_v = max(local_view.z, 1e-4);
        bounce.pdf = p_specular * ggx_d(h.z, max(a, 1e-4)) * ggx_g1(n_dot_v, a) / (4.0 * n_dot_v);
    }
    else
    {
        local_next = sample_cosine_hemisphere(rng_next2(rng));
        float3 next = tangent * local_next.x + bitangent * local_next.y + surface.normal * local_next.z;
        float3 h = normalize(view + next);
        bounce.weight = surface.diffuse_albedo * (1.0 - fresnel_schlick(surface.f0, saturate(dot(view, h)))) / (1.0 - p_specular);
        bounce.pdf = (1.0 - p_specular) * local_next.z * INV_PI;
    }
    bounce.direction = tangent * local_next.x + bitangent * local_next.y + surface.normal * local_next.z;
    bounce.valid = dot(bounce.direction, surface.geometric_normal) > 0.0;
    return bounce;
}

#endif
