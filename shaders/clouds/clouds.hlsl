// Volumetric clouds: what a cloud is (the density function), how it is lit,
// and the ray march that turns the two into pixels.
//
// Clouds live in a layer between two altitudes. Their density at a point is
// built up in stages, each cheap enough to skip the next when it comes out
// empty:
//
//   coverage  a slowly varying 2D "weather" value: is there a cloud here at all
//   profile   how the cloud's density changes from its flat base to its top
//   shape     3D Perlin-Worley noise: the big billows
//   detail    higher-frequency Worley noise that erodes the edges into wisps
//
// The model follows Schneider's "Nubis" and Hillaire's Frostbite clouds.
#ifndef TARN_CLOUDS_CLOUDS_HLSL
#define TARN_CLOUDS_CLOUDS_HLSL

#include "sky/sky.hlsl"

static const float CLOUD_PLANET_RADIUS = 6360000.0; // meters
static const float CLOUD_EXTINCTION = 0.014;        // per meter at density 1
static const float CLOUD_MAX_DISTANCE = 90000.0;    // meters

float cloud_remap(float value, float low, float high, float new_low, float new_high)
{
    return new_low + (value - low) / (high - low) * (new_high - new_low);
}

// Altitude above sea level of a world position, including the planet's
// curvature (which is what makes distant clouds sink toward the horizon).
float cloud_altitude(float3 position)
{
    float2 offset = position.xz - g_frame.camera_position.xz;
    return position.y - dot(offset, offset) / (2.0 * CLOUD_PLANET_RADIUS);
}

// Cloud density (0..1) at a world position. `detailed` adds the edge erosion;
// light marching and shadows skip it.
float cloud_density(float3 position, bool detailed)
{
    float base = g_frame.cloud_layer.x;
    float top = g_frame.cloud_layer.y;
    float height = (cloud_altitude(position) - base) / (top - base);
    if (height <= 0.0 || height >= 1.0)
        return 0.0;

    Texture3D<float4> base_noise = ResourceDescriptorHeap[g_frame.cloud_base_noise];
    float2 wind = g_frame.cloud_wind.xy;

    // Weather: two scales of noise decide where clouds gather. `cloudiness`
    // is 0 in clear patches of sky and 1 in the middle of a cloud field; the
    // coverage setting moves the dividing line.
    float2 weather_uv = (position.xz + wind) / 53000.0;
    float weather = base_noise.SampleLevel(g_linear_wrap, float3(weather_uv, 0.37), 0.0).r * 0.7
                  + base_noise.SampleLevel(g_linear_wrap, float3(weather_uv * 2.7 + 0.4, 0.71), 0.0).r * 0.3;
    weather = saturate((weather - 0.42) / 0.42);
    float clear_below = 1.0 - g_frame.cloud_layer.z;
    float cloudiness = smoothstep(clear_below - 0.2, clear_below + 0.2, weather);
    if (cloudiness <= 0.0)
        return 0.0;

    // Vertical profile: a firm flat base and a rounded top. Denser weather
    // grows taller clouds.
    float tallness = lerp(0.3, 1.0, cloudiness * cloudiness);
    float profile = saturate(height / 0.06) * saturate((tallness - height) / (0.45 * tallness));
    if (profile <= 0.0)
        return 0.0;

    // Shape: billowy Perlin-Worley noise with smaller Worley bumps carved
    // out of it, thresholded so that less cloudy weather leaves smaller,
    // more scattered clouds.
    float3 shape_uvw = float3(position.x + wind.x * 1.3, position.y, position.z + wind.y * 1.3) / 6100.0;
    float4 noise = base_noise.SampleLevel(g_linear_wrap, shape_uvw, 0.0);
    float billows = noise.g * 0.625 + noise.b * 0.25 + noise.a * 0.125;
    float shape = noise.r - (1.0 - billows) * 0.35;
    float threshold = lerp(0.72, 0.36, cloudiness);
    float density = (shape * lerp(0.75, 1.0, profile) - threshold) / (1.0 - threshold);
    density = saturate(density * 3.0) * profile;
    if (density <= 0.0)
        return 0.0;

    if (detailed)
    {
        Texture3D<float4> detail_noise = ResourceDescriptorHeap[g_frame.cloud_detail_noise];
        float3 detail_uvw = float3(position.x + wind.x * 1.6, position.y, position.z + wind.y * 1.6) / 700.0;
        float3 cells = detail_noise.SampleLevel(g_linear_wrap, detail_uvw, 0.0).rgb;
        float wisps = cells.r * 0.625 + cells.g * 0.25 + cells.b * 0.125;
        // Wispy at the base, billowy at the top.
        float erosion = lerp(wisps, 1.0 - wisps, saturate(height * 5.0));
        density = saturate(cloud_remap(density, erosion * 0.4, 1.0, 0.0, 1.0));
    }
    // Clouds are denser toward their tops.
    return density * lerp(0.7, 1.3, height);
}

float henyey_greenstein(float cos_angle, float g)
{
    float g2 = g * g;
    return (1.0 - g2) / (4.0 * PI * pow(1.0 + g2 - 2.0 * g * cos_angle, 1.5));
}

// Optical depth (density times distance) between a point and the sun.
float cloud_sun_optical_depth(float3 position)
{
    static const float distances[6] = { 30.0, 90.0, 190.0, 360.0, 650.0, 1150.0 };
    float3 sun = g_frame.sun_direction.xyz;
    float depth = 0.0;
    float previous = 0.0;
    for (int i = 0; i < 6; i++)
    {
        float t = distances[i];
        depth += cloud_density(position + sun * ((previous + t) * 0.5), false) * (t - previous);
        previous = t;
    }
    return depth * CLOUD_EXTINCTION * g_frame.cloud_layer.w;
}

// The two distances at which altitude(t) = a t^2 + b t + c crosses zero,
// computed in a way that stays accurate when `a` is tiny.
void cloud_crossings(float a, float b, float c, float discriminant, out float near, out float far)
{
    float q = -0.5 * (b + (b < 0.0 ? -1.0 : 1.0) * sqrt(discriminant));
    float r0 = q / a;
    float r1 = abs(q) > 0.0 ? c / q : r0;
    near = min(r0, r1);
    far = max(r0, r1);
}

// The stretch of a ray (in meters from its origin) that lies inside the
// cloud layer. Returns false if there is none. Altitude along a ray is a
// parabola in distance because of the planet's curvature.
bool cloud_layer_span(float3 origin, float3 direction, out float t_start, out float t_end)
{
    t_start = 0.0;
    t_end = 0.0;
    float a = max(dot(direction.xz, direction.xz) / (2.0 * CLOUD_PLANET_RADIUS), 1.0e-12);
    float b = direction.y;
    float c_top = origin.y - g_frame.cloud_layer.y;
    float c_base = origin.y - g_frame.cloud_layer.x;

    // The ray is below the layer's top between top_0 and top_1...
    float disc_top = b * b - 4.0 * a * c_top;
    if (disc_top < 0.0)
        return false;
    float top_0, top_1;
    cloud_crossings(a, b, c_top, disc_top, top_0, top_1);

    // ...and below its base between base_0 and base_1, if it dips that low.
    float disc_base = b * b - 4.0 * a * c_base;
    if (disc_base <= 0.0)
    {
        t_start = max(top_0, 0.0);
        t_end = top_1;
    }
    else
    {
        float base_0, base_1;
        cloud_crossings(a, b, c_base, disc_base, base_0, base_1);
        if (base_0 > 0.0)
        {
            // Coming down through the layer from above or inside it.
            t_start = max(top_0, 0.0);
            t_end = base_0;
        }
        else
        {
            // Below the layer (or past the dip): climbing up into it.
            t_start = max(base_1, 0.0);
            t_end = top_1;
        }
    }
    t_end = min(t_end, CLOUD_MAX_DISTANCE);
    return t_end > t_start;
}

struct CloudResult
{
    float3 radiance;     // light scattered toward the eye (nits)
    float transmittance; // fraction of what is behind the clouds that shows through
    float distance;      // typical distance to the visible cloud (meters)
};

// Marches a ray through the cloud layer. `max_distance` is where the ray
// hits solid ground (or a huge number); `jitter` (0..1) offsets the samples
// so that noise, not banding, is what a low step count costs.
CloudResult march_clouds(float3 origin, float3 direction, float max_distance, float jitter, int quality_steps)
{
    CloudResult result;
    result.radiance = 0.0;
    result.transmittance = 1.0;
    result.distance = CLOUD_MAX_DISTANCE;

    float t_start, t_end;
    if (g_frame.cloud_layer.z <= 0.0 || !cloud_layer_span(origin, direction, t_start, t_end))
        return result;
    t_end = min(t_end, max_distance);
    if (t_end <= t_start)
        return result;

    float3 sun = g_frame.sun_direction.xyz;
    float cos_sun = dot(direction, sun);
    float extinction_scale = CLOUD_EXTINCTION * g_frame.cloud_layer.w;
    float layer_base = g_frame.cloud_layer.x;
    float layer_height = g_frame.cloud_layer.y - g_frame.cloud_layer.x;

    // Light does not change much across a ray; fetch it once.
    float3 middle = origin + direction * lerp(t_start, t_end, 0.3);
    float3 sunlight = g_frame.sun_illuminance.rgb
                    * sun_transmittance(GROUND_RADIUS + max(cloud_altitude(middle), 0.0) * 1e-3, sun.y);
    float3 sky_light = atmosphere_radiance(float3(0.0, 1.0, 0.0)) * 0.6
                     + atmosphere_radiance(normalize(float3(direction.x, 0.25, direction.z))) * 0.4;

    // Long steps while in clear air, short ones inside a cloud.
    float fine_step = clamp((t_end - t_start) / quality_steps, 35.0, 400.0);
    float coarse_step = fine_step * 3.0;
    float t = t_start + jitter * coarse_step;
    int empty = 3;
    float distance_sum = 0.0;
    float weight_sum = 0.0;

    for (int i = 0; i < quality_steps * 2 && t < t_end && result.transmittance > 0.01; i++)
    {
        float3 position = origin + direction * t;
        if (empty >= 3)
        {
            // Coarse search.
            if (cloud_density(position, false) > 0.0)
            {
                // Found something: back up and switch to fine steps.
                t = max(t - coarse_step + fine_step * jitter, t_start);
                empty = 0;
            }
            else
            {
                t += coarse_step;
            }
            continue;
        }

        float density = cloud_density(position, true);
        if (density > 0.0)
        {
            empty = 0;
            float extinction = density * extinction_scale;
            float sun_depth = cloud_sun_optical_depth(position);

            // Light scatters many times inside a cloud, which is why clouds
            // are white rather than transparent. Each successive "octave"
            // stands for light that has bounced more: it has forgotten which
            // way it was going (lower eccentricity) and found ways around
            // the thick parts (lower attenuation). After Wrenninge et al.
            static const float3 octaves[4] = {
                // (contribution, attenuation, eccentricity)
                float3(1.0, 1.0, 1.0),
                float3(0.9, 0.4, 0.5),
                float3(0.7, 0.15, 0.2),
                float3(0.5, 0.05, 0.05),
            };
            float3 scattered = 0.0;
            for (int octave = 0; octave < 4; octave++)
            {
                float3 o = octaves[octave];
                float phase = lerp(henyey_greenstein(cos_sun, -0.25 * o.z), henyey_greenstein(cos_sun, 0.8 * o.z), 0.65);
                scattered += sunlight * (o.x * phase * exp(-sun_depth * o.y));
            }
            // Skylight, strongest at the top of the cloud.
            float height = saturate((cloud_altitude(position) - layer_base) / layer_height);
            scattered += sky_light * (lerp(0.35, 1.0, height) * exp(-density * 2.0 * (1.0 - height)) * 0.5);

            float step_transmittance = exp(-extinction * fine_step);
            float3 source = scattered * extinction;
            result.radiance += result.transmittance * (source - source * step_transmittance) / extinction;
            float absorbed = result.transmittance * (1.0 - step_transmittance);
            distance_sum += absorbed * t;
            weight_sum += absorbed;
            result.transmittance *= step_transmittance;
        }
        else
        {
            empty++;
        }
        t += fine_step;
    }

    if (weight_sum > 0.0)
        result.distance = distance_sum / weight_sum;
    if (result.transmittance <= 0.01)
        result.transmittance = 0.0;

    // Haze between the eye and the cloud: distant clouds fade into the sky.
    float mean_altitude = (max(origin.y, 0.0) + layer_base) * 0.5e-3;
    float3 haze = RAYLEIGH_SCATTERING * (exp(-mean_altitude / RAYLEIGH_SCALE_HEIGHT) * g_frame.atmosphere.x)
                + (MIE_SCATTERING + MIE_ABSORPTION) * (exp(-mean_altitude / MIE_SCALE_HEIGHT) * g_frame.atmosphere.y);
    float3 fade = exp(-haze * (result.distance * 1e-3));
    float opacity = 1.0 - result.transmittance;
    result.radiance = result.radiance * fade + atmosphere_radiance(direction) * (opacity * (1.0 - fade));
    return result;
}

// A different pseudo-random value per pixel and per frame, arranged so that
// neighboring pixels get well-spread values (Jimenez's interleaved gradient
// noise).
float interleaved_gradient_noise(float2 pixel, uint frame)
{
    pixel += 5.588238 * float(frame % 64);
    return frac(52.9829189 * frac(dot(pixel, float2(0.06711056, 0.00583715))));
}

#endif
