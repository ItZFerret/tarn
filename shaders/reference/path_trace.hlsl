// The reference integrator: an unbiased progressive path tracer.
//
// It is deliberately simple and makes no real-time compromises. Every other
// lighting path in Tarn is judged against its output. Each dispatch adds one
// sample per pixel to a running average.
//
// Water is found and crossed separately: see reference/water_path.hlsl.
// Clouds are path traced too (p_trace_clouds): see reference/cloud_path.hlsl.
#include "lighting/shade_hit.hlsl"
#include "reference/water_path.hlsl"
#include "reference/cloud_path.hlsl"

cbuffer Pass : register(b2)
{
    uint p_accumulation; // RWTexture2D<float4>, running average of radiance
    uint p_sample_index; // how many samples the average already holds
    uint p_max_bounces;
    uint p_trace_clouds; // 1: path trace the clouds; 0: composite the real-time ones
    uint p_clouds;         // Texture2D<float4>, half resolution, or INVALID_INDEX
    uint p_cloud_distance; // Texture2D<float>, kilometers
    uint p_pad0;
    uint p_pad1;
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= uint2(g_frame.render_size.xy)))
        return;
    RWTexture2D<float4> accumulation = ResourceDescriptorHeap[p_accumulation];
    Rng rng = rng_init(pixel, p_sample_index);

    // A random position inside the pixel antialiases the image as it converges.
    float2 uv = (pixel + rng_next2(rng)) * g_frame.render_size.zw;
    float3 origin = g_frame.camera_position.xyz;
    float3 direction = normalize(world_from_depth(uv, 0.5) - origin);

    float3 radiance = 0.0;
    float3 throughput = 1.0;
    float primary_distance = -1.0;
    bool fresh;
    bool in_water = camera_submersion(fresh) > 0.0;
    // Whether the path has only met water surfaces, which reflect and bend
    // light without spreading it: the sun's disc is then seen directly.
    bool only_water = true;
    // How far the path has come, for the width of its footprint.
    float path_length = 0.0;
    float pixel_angle = 2.0 / (g_frame.proj[1][1] * g_frame.render_size.y);
    bool trace_clouds = p_trace_clouds != 0;
    // Surfaces (and water surfaces) visited, and scatterings in clouds.
    uint bounce = 0;
    uint cloud_events = 0;
    while (bounce <= p_max_bounces)
    {
        // Whether this is still the ray from the camera.
        bool camera_ray = bounce == 0 && cloud_events == 0;
        HitInfo hit = trace_ray(origin, direction, 0.0, 1.0e7);
        WaterHit water = find_water(origin, direction, hit.hit ? hit.t : 1.0e7);
        float segment = water.found ? water.t : hit.t;

        // A droplet in the way scatters the path somewhere else.
        float cloud_t;
        if (trace_clouds && !in_water && sample_cloud_collision(origin, direction, segment, rng, cloud_t))
        {
            if (cloud_events >= CLOUD_MAX_EVENTS)
                break;
            if (camera_ray)
                primary_distance = cloud_t;
            path_length += cloud_t;
            origin += direction * cloud_t;
            radiance += throughput * cloud_sun_light(origin, direction);
            throughput *= CLOUD_ALBEDO;
            direction = sample_cloud_phase(direction, rng);
            only_water = false;
            cloud_events++;
            continue;
        }

        if (in_water)
            travel_through_water(origin, direction, segment, fresh, radiance, throughput);
        path_length += segment;
        if (camera_ray)
            primary_distance = water.found || hit.hit ? segment : -1.0;
        if (water.found)
        {
            fresh = water.fresh;
            float3 position = origin + direction * water.t;
            direction = cross_water_surface(position, direction, max(path_length * pixel_angle, 0.01), fresh, in_water, origin, rng);
            bounce++;
            continue;
        }
        if (!hit.hit)
        {
            // The sun is sampled explicitly at every hit, so its disc only
            // counts when the camera looks straight at it (or at its
            // reflection in water). Without traced clouds, the camera sees
            // the full-detail real-time clouds (composited below) and other
            // rays see the cloud panorama; with them, rays already went
            // through the clouds and only the clear sky is left.
            if (in_water)
                break; // lost in deep water: its glow is already counted
            float3 sky = trace_clouds ? atmosphere_radiance(direction) : sky_radiance(direction);
            if (camera_ray)
                radiance += atmosphere_radiance(direction) + celestial_radiance(direction);
            else if (only_water)
                radiance += throughput * (sky + celestial_radiance(direction));
            else
                radiance += throughput * sky;
            break;
        }
        only_water = false;

        Surface surface = surface_from_hit(hit, direction, 0.0);
        float3 view = -direction;
        radiance += throughput * surface.emissive;
        radiance += throughput * shade_direct(surface, view, rng);

        // Choose which lobe to continue along, in proportion to how much
        // light each one reflects.
        float n_dot_v = max(dot(surface.normal, view), 1e-4);
        float specular_weight = luminance(specular_albedo_estimate(surface.f0, surface.roughness, n_dot_v));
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
            // Sampling visible normals leaves exactly F * G1(light) as the weight.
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
        // so the average is unchanged.
        if (bounce >= 2)
        {
            float survive = clamp(max3(throughput), 0.05, 1.0);
            if (rng_next(rng) > survive)
                break;
            throughput /= survive;
        }
        origin = offset_ray_origin(surface.position, surface.geometric_normal);
        direction = next;
        bounce++;
    }

    // Haze between the camera and the first surface. (The air is not path
    // traced; it comes from the same tables the real-time path uses.)
    if (primary_distance >= 0.0)
        radiance = apply_aerial_perspective(radiance, uv, primary_distance);

    // Without traced clouds: the real-time clouds in front of whatever the
    // camera ray reached.
    if (!trace_clouds)
    {
        float4 clouds = clouds_in_front(p_clouds, p_cloud_distance, uv, primary_distance >= 0.0 ? primary_distance : 1.0e9);
        radiance = radiance * clouds.a + clouds.rgb;
    }

    float3 previous = p_sample_index == 0 ? 0.0 : accumulation[pixel].rgb;
    accumulation[pixel] = float4(lerp(previous, radiance, 1.0 / (p_sample_index + 1.0)), 1.0);
}
