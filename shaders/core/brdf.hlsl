// The surface reflectance model shared by every integrator: Lambertian
// diffuse plus a GGX microfacet specular lobe (the glTF metallic-roughness
// model). Rasterized lighting, the hybrid tracer and the path tracers all call
// these functions, so they agree by construction.
#ifndef TARN_CORE_BRDF_HLSL
#define TARN_CORE_BRDF_HLSL

#include "core/math.hlsl"

// Roughness below this is clamped to keep the specular lobe numerically sane.
static const float MIN_ROUGHNESS = 0.03;

// What a ray or a pixel hit: everything shading needs.
struct Surface
{
    float3 position;
    float3 normal;           // shading normal (with normal mapping)
    float3 geometric_normal; // true surface normal
    float3 diffuse_albedo;   // base_color * (1 - metallic)
    float3 f0;               // specular reflectance at normal incidence
    float roughness;         // perceptual (linear) roughness
    float3 emissive;
    float opacity;
};

float3 fresnel_schlick(float3 f0, float v_dot_h)
{
    return f0 + (1.0 - f0) * pow5(1.0 - v_dot_h);
}

// GGX normal distribution. `a` is roughness squared.
float ggx_d(float n_dot_h, float a)
{
    float a2 = a * a;
    float d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d);
}

// Height-correlated Smith visibility term (includes the 1 / (4 NdotL NdotV)).
float ggx_visibility(float n_dot_l, float n_dot_v, float a)
{
    float a2 = a * a;
    float lambda_v = n_dot_l * sqrt(n_dot_v * n_dot_v * (1.0 - a2) + a2);
    float lambda_l = n_dot_v * sqrt(n_dot_l * n_dot_l * (1.0 - a2) + a2);
    return 0.5 / max(lambda_v + lambda_l, 1e-6);
}

// The two lobes evaluated separately, each already multiplied by NdotL.
// They stay separate because the denoiser works on diffuse and specular
// signals independently.
struct BrdfEval
{
    float3 diffuse;
    float3 specular;
};

BrdfEval evaluate_brdf(Surface s, float3 v, float3 l)
{
    BrdfEval result;
    result.diffuse = 0.0;
    result.specular = 0.0;
    float n_dot_l = dot(s.normal, l);
    if (n_dot_l <= 0.0)
        return result;
    float n_dot_v = max(dot(s.normal, v), 1e-4);
    float3 h = normalize(v + l);
    float n_dot_h = saturate(dot(s.normal, h));
    float v_dot_h = saturate(dot(v, h));
    float a = pow2(max(s.roughness, MIN_ROUGHNESS));

    float3 fresnel = fresnel_schlick(s.f0, v_dot_h);
    result.specular = fresnel * (ggx_d(n_dot_h, a) * ggx_visibility(n_dot_l, n_dot_v, a) * n_dot_l);
    // Energy not reflected specularly is available to the diffuse lobe.
    result.diffuse = s.diffuse_albedo * (1.0 - fresnel) * (INV_PI * n_dot_l);
    return result;
}

// --- Sampling -------------------------------------------------------------

// Cosine-weighted direction around +Z. pdf = z / PI.
float3 sample_cosine_hemisphere(float2 u)
{
    float r = sqrt(u.x);
    float phi = TAU * u.y;
    return float3(r * cos(phi), r * sin(phi), sqrt(max(0.0, 1.0 - u.x)));
}

// Uniform direction inside a cone around +Z with the given cos(half-angle).
float3 sample_cone(float2 u, float cos_theta_max)
{
    float cos_theta = 1.0 - u.x * (1.0 - cos_theta_max);
    float sin_theta = sqrt(max(0.0, 1.0 - cos_theta * cos_theta));
    float phi = TAU * u.y;
    return float3(sin_theta * cos(phi), sin_theta * sin(phi), cos_theta);
}

// Samples the GGX distribution of visible normals (Heitz 2018). `ve` is the
// view direction in tangent space (z up); returns the half vector.
float3 sample_ggx_vndf(float3 ve, float a, float2 u)
{
    float3 vh = normalize(float3(a * ve.x, a * ve.y, ve.z));
    float lensq = vh.x * vh.x + vh.y * vh.y;
    float3 t1 = lensq > 0.0 ? float3(-vh.y, vh.x, 0.0) / sqrt(lensq) : float3(1.0, 0.0, 0.0);
    float3 t2 = cross(vh, t1);
    float r = sqrt(u.x);
    float phi = TAU * u.y;
    float p1 = r * cos(phi);
    float p2 = r * sin(phi);
    float s = 0.5 * (1.0 + vh.z);
    p2 = (1.0 - s) * sqrt(max(0.0, 1.0 - p1 * p1)) + s * p2;
    float3 nh = p1 * t1 + p2 * t2 + sqrt(max(0.0, 1.0 - p1 * p1 - p2 * p2)) * vh;
    return normalize(float3(a * nh.x, a * nh.y, max(0.0, nh.z)));
}

// Smith G1 for GGX.
float ggx_g1(float n_dot_x, float a)
{
    float a2 = a * a;
    return 2.0 * n_dot_x / (n_dot_x + sqrt(a2 + (1.0 - a2) * n_dot_x * n_dot_x));
}

// Approximate directional albedo of the specular lobe (Karis 2014 mobile
// fit). Used to demodulate specular radiance before denoising and to weigh
// the choice between lobes when sampling.
float3 specular_albedo_estimate(float3 f0, float roughness, float n_dot_v)
{
    float4 c0 = float4(-1.0, -0.0275, -0.572, 0.022);
    float4 c1 = float4(1.0, 0.0425, 1.04, -0.04);
    float4 r = roughness * c0 + c1;
    float a004 = min(r.x * r.x, exp2(-9.28 * n_dot_v)) * r.x + r.y;
    float2 ab = float2(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + ab.y;
}

#endif
