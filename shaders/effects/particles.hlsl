// Draws particles: volcanic smoke, steam where lava meets the sea, spray at
// the foot of waterfalls and glowing lava thrown up from a lava lake.
//
// Nothing is simulated: every particle's position is a function of time.
// Each emitter owns a fixed range of particles (see `GpuEmitter`); particle
// k of an emitter is born, lives and dies on a loop, staggered against its
// siblings, and is given fresh random numbers each time round. Lava bursts
// instead follow the burst clock shared with the application
// (lava_burst_clock()), so that the lights it flares fire with them.
//
// Each particle is a camera-facing quad of six vertices. Smoke, steam and
// spray are lit soft puffs blended over the scene; bursts are additive
// glowing blobs stretched along their motion.
#include "effects/effects_common.hlsl"

// Mirrors `GpuEmitter` in crates/tarn_render/src/effects.rs.
struct GpuEmitter
{
    float3 position;
    uint kind; // 0 smoke, 1 steam, 2 mist, 3 lava bursts
    float radius;
    float strength;
    uint seed;
    uint first; // index of its first particle
    uint count; // particles it owns
    uint3 _pad;
};

static const uint KIND_SMOKE = 0;
static const uint KIND_STEAM = 1;
static const uint KIND_MIST = 2;
static const uint KIND_BURST = 3;

struct VsOut
{
    float4 position : SV_Position;
    float3 world : WORLD;
    float2 corner : CORNER;            // -1..1 across the quad
    nointerpolation float4 color : COLOR; // rgb = radiance (nits), a = opacity (0 for glowing blobs)
    nointerpolation float size : SIZE;    // half-width of the quad, meters
};

struct Particle
{
    float3 position;
    float3 velocity; // m/s, to stretch fast ones along their motion
    float size;      // half-width, meters
    float opacity;
    float3 albedo;
    float3 emission; // nits
};

// A random value for particle `index`'s `life`-th life, `salt` picking which.
float particle_random(uint seed, uint index, uint life, uint salt)
{
    return effects_hash01(seed + salt * 0x632be5abu, index * 0x2545f491u + life);
}

float3 random_in_disc(GpuEmitter emitter, uint index, uint life, float spread)
{
    float angle = particle_random(emitter.seed, index, life, 1) * TAU;
    float distance = sqrt(particle_random(emitter.seed, index, life, 2)) * emitter.radius * spread;
    return float3(cos(angle), 0.0, sin(angle)) * distance;
}

// Wind that carries a plume, stronger aloft than at the ground. With no
// wind it still leans a little, the way plumes do.
float2 plume_wind(float height)
{
    float2 wind = g_frame.wind.xy;
    if (dot(wind, wind) < 0.25)
        wind = float2(1.5, 0.6);
    return wind * (1.0 + height / 250.0);
}

// Large, slow swirls that keep puffs from moving in straight lines.
float3 billow(float3 position, float time, float scale)
{
    Texture3D<float4> noise = ResourceDescriptorHeap[g_frame.cloud_base_noise];
    float3 p = position / scale + float3(0.0, 0.0, time * 0.01);
    float4 a = noise.SampleLevel(g_linear_wrap, p, 0.0);
    float4 b = noise.SampleLevel(g_linear_wrap, p.zxy + 0.31, 0.0);
    return float3(a.g - 0.5, b.b - 0.5, a.b - 0.5) * 2.0;
}

// Fraction of sunlight reaching a puff of half-width `size` at `position`
// past the terrain: a short march over the heightmap toward the sun, soft by
// about the puff's size. (Not a ray query: those are kept out of vertex
// shaders, where the first version of this shader used one and the GPU
// faulted.)
float terrain_sun_visibility(float3 position, float size)
{
    float3 sun = g_frame.sun_direction.xyz;
    if (sun.y <= 0.0)
        return 0.0;
    if (g_frame.terrain_extent.w <= 0.0 || any(!isfinite(position)))
        return 1.0;
    float visibility = 1.0;
    float stride = max(size, 3.0);
    for (uint i = 1; i <= 16; i++)
    {
        float t = stride * 0.5 * i * i;
        float3 p = position + sun * t;
        float clearance = p.y - terrain_height(p.xz);
        visibility = min(visibility, saturate(clearance / (size + 0.05 * t) + 0.5));
        if (visibility <= 0.0 || p.y > 2500.0)
            break;
    }
    return visibility;
}

// Where a particle on a loop of `lifetime` seconds is in its life: x = age
// in seconds, y = which life (an integer).
float2 particle_age(GpuEmitter emitter, uint index, float lifetime)
{
    float offset = (index + effects_hash01(emitter.seed, index)) / max(emitter.count, 1u);
    float cycles = g_frame.time / lifetime + offset;
    return float2(frac(cycles) * lifetime, floor(cycles));
}

Particle smoke(GpuEmitter emitter, uint index)
{
    static const float LIFETIME = 75.0;
    float2 age_life = particle_age(emitter, index, LIFETIME);
    float age = age_life.x;
    uint life = uint(age_life.y);
    float t = age / LIFETIME;

    // Gas leaves the vent fast and hot, slows as it mixes with air, and
    // rises a few hundred meters before spreading out.
    float rise = 700.0 * sqrt(emitter.strength) * (1.0 - exp(-age / 24.0));
    float3 start = emitter.position + random_in_disc(emitter, index, life, 0.7);
    float3 position = start + float3(0.0, rise, 0.0);
    float2 wind = plume_wind(rise);
    position.xz += wind * age * (0.35 + 0.65 * t);
    float size = (25.0 + 160.0 * sqrt(t)) * sqrt(max(emitter.strength, 0.1));
    position += billow(position, g_frame.time, 220.0) * (6.0 + 0.6 * size);

    Particle particle;
    particle.position = position;
    particle.velocity = 0.0;
    particle.size = size;
    // Thin gas: it takes many overlapping puffs to hide the sky.
    particle.opacity = 0.11 * smoothstep(0.0, 4.0, age) * (1.0 - smoothstep(0.45, 1.0, t));
    // Near the vent the plume is mostly steam; higher up, gray volcanic
    // haze.
    float darkness = particle_random(emitter.seed, index, life, 3);
    particle.albedo = lerp(float3(0.55, 0.56, 0.58), float3(0.33, 0.33, 0.34) * (0.8 + 0.4 * darkness), smoothstep(0.0, 0.35, t));
    // Lit from below by the lava, strongly near the vent.
    particle.emission = p_effects.glow.rgb * exp(-rise / 90.0) * particle.albedo * INV_PI;
    return particle;
}

Particle steam(GpuEmitter emitter, uint index)
{
    static const float LIFETIME = 22.0;
    float2 age_life = particle_age(emitter, index, LIFETIME);
    float age = age_life.x;
    uint life = uint(age_life.y);
    float t = age / LIFETIME;

    float rise = 260.0 * sqrt(emitter.strength) * (1.0 - exp(-age / 9.0));
    float3 position = emitter.position + random_in_disc(emitter, index, life, 1.0) + float3(0.0, rise, 0.0);
    position.xz += plume_wind(rise) * age * 0.8;
    float size = (10.0 + 70.0 * sqrt(t)) * sqrt(max(emitter.strength, 0.1));
    position += billow(position, g_frame.time, 90.0) * (3.0 + 0.5 * size);

    Particle particle;
    particle.position = position;
    particle.velocity = 0.0;
    particle.size = size;
    particle.opacity = 0.15 * smoothstep(0.0, 1.5, age) * (1.0 - smoothstep(0.3, 1.0, t));
    particle.albedo = 0.82;
    particle.emission = 0.0;
    return particle;
}

Particle mist(GpuEmitter emitter, uint index)
{
    static const float LIFETIME = 5.0;
    float2 age_life = particle_age(emitter, index, LIFETIME);
    float age = age_life.x;
    uint life = uint(age_life.y);
    float t = age / LIFETIME;

    // Spray blasts out from where the water lands, then drifts and settles.
    float3 outward = random_in_disc(emitter, index, life, 1.0);
    float burst_out = 1.0 - exp(-age / 0.8);
    float3 position = emitter.position + outward * (0.4 + 1.6 * burst_out);
    position.y += 8.0 * sqrt(emitter.strength) * burst_out * (0.5 + particle_random(emitter.seed, index, life, 4));
    position.xz += g_frame.wind.xy * age * 0.6;
    float size = (1.2 + 5.0 * sqrt(t)) * sqrt(max(emitter.strength, 0.1)) + 0.08 * emitter.radius;

    Particle particle;
    particle.position = position;
    particle.velocity = 0.0;
    particle.size = size;
    // Spray is thin: many faint puffs, not a few thick ones.
    particle.opacity = 0.06 * smoothstep(0.0, 0.4, age) * (1.0 - smoothstep(0.3, 1.0, t));
    particle.albedo = 0.85;
    particle.emission = 0.0;
    return particle;
}

Particle lava_burst(GpuEmitter emitter, uint index)
{
    float2 clock = lava_burst_clock(emitter.seed, g_frame.time);
    uint burst = uint(clock.x);
    float burst_age = clock.y;
    float size_of_burst = lava_burst_size(emitter.seed, burst);

    Particle particle;
    particle.velocity = 0.0;
    particle.albedo = 0.0;
    particle.opacity = 0.0;
    particle.emission = 0.0;
    particle.position = emitter.position;
    particle.size = 0.0;
    // Small bursts throw up only some of the blobs.
    if (particle_random(emitter.seed, index, burst, 5) > size_of_burst)
        return particle;

    // Blobs leave over the first second or so of the burst, from a vent
    // somewhere on the lake.
    float delay = 1.3 * pow(particle_random(emitter.seed, index, burst, 6), 2.0);
    float age = burst_age - delay;
    if (age <= 0.0)
        return particle;
    float3 vent = random_in_disc(emitter, burst, 0, 0.6);
    float up = (25.0 + 45.0 * particle_random(emitter.seed, index, burst, 7)) * (0.5 + 0.5 * size_of_burst);
    float angle = particle_random(emitter.seed, index, burst, 8) * TAU;
    float sideways = 2.0 + 9.0 * particle_random(emitter.seed, index, burst, 9);
    float3 launch = float3(cos(angle) * sideways, up, sin(angle) * sideways);
    static const float GRAVITY = 9.81;
    float3 position = emitter.position + vent + launch * age + float3(0.0, -0.5 * GRAVITY * age * age, 0.0);
    // Gone once it falls back into the lake.
    if (position.y < emitter.position.y - 0.5)
        return particle;

    particle.position = position;
    particle.velocity = launch + float3(0.0, -GRAVITY * age, 0.0);
    particle.size = (1.2 + 2.5 * particle_random(emitter.seed, index, burst, 10)) * (0.6 + 0.4 * size_of_burst);
    // Glowing yellow as it leaves, dimming to red as it cools in the air.
    float cooling = saturate(age / 4.0);
    particle.emission = lava_color(1.0 - cooling) * 4500.0 * exp(-age / 1.8);
    return particle;
}

VsOut vs_main(uint vertex_id : SV_VertexID)
{
    uint index = vertex_id / 6;
    uint corner_id = vertex_id % 6;
    static const float2 CORNERS[6] = {
        float2(-1, -1), float2(1, -1), float2(-1, 1),
        float2(-1, 1), float2(1, -1), float2(1, 1),
    };

    VsOut output = (VsOut)0;
    output.position = float4(0.0, 0.0, -1.0, 1.0); // off screen unless filled in below

    // Which emitter owns this particle.
    StructuredBuffer<GpuEmitter> emitters = ResourceDescriptorHeap[p_effects.emitters];
    GpuEmitter emitter = (GpuEmitter)0;
    bool found = false;
    for (uint e = 0; e < p_effects.emitter_count; e++)
    {
        GpuEmitter candidate = emitters[e];
        if (index >= candidate.first && index < candidate.first + candidate.count)
        {
            emitter = candidate;
            found = true;
            break;
        }
    }
    if (!found)
        return output;
    uint local = index - emitter.first;

    Particle particle;
    if (emitter.kind == KIND_SMOKE)
        particle = smoke(emitter, local);
    else if (emitter.kind == KIND_STEAM)
        particle = steam(emitter, local);
    else if (emitter.kind == KIND_MIST)
        particle = mist(emitter, local);
    else
        particle = lava_burst(emitter, local);
    if (particle.size <= 0.0 || (particle.opacity <= 0.0 && max3(particle.emission) <= 0.0))
        return output;

    // Light the puff once, at its center: sun (with a shadow ray), sky, and
    // its own glow.
    float3 radiance = particle.emission;
    if (particle.opacity > 0.0)
    {
        float3 sun_light = sun_illuminance(particle.position) * terrain_sun_visibility(particle.position, particle.size);
        // Thick smoke shades its own far side: light it as half facing the
        // sun on average, the bulk of it scattering forward.
        float3 view = normalize(g_frame.camera_position.xyz - particle.position);
        float forward = 0.5 + 0.5 * pow(saturate(dot(-view, g_frame.sun_direction.xyz)), 4.0);
        radiance += particle.albedo * INV_PI * (sun_light * (0.45 + forward) + sky_irradiance() * 0.8);
    }

    // A camera-facing quad; fast blobs stretch along their motion.
    float3 right = g_frame.view[0].xyz;
    float3 up = g_frame.view[1].xyz;
    float2 corner = CORNERS[corner_id];
    float3 offset = (right * corner.x + up * corner.y) * particle.size;
    float speed = length(particle.velocity);
    if (speed > 1.0)
    {
        float3 to_camera = normalize(g_frame.camera_position.xyz - particle.position);
        float3 along = particle.velocity / speed;
        float3 side = safe_normalize(cross(along, to_camera), right);
        float stretch = particle.size + speed * 0.05;
        offset = side * corner.x * particle.size + along * corner.y * stretch;
    }
    float3 world = particle.position + offset;

    output.world = world;
    output.corner = corner;
    output.color = float4(radiance, particle.opacity);
    output.size = particle.size;
    output.position = mul(g_frame.view_proj, float4(world, 1.0));
    return output;
}

EffectsOut ps_main(VsOut input)
{
    float r2 = dot(input.corner, input.corner);
    if (r2 >= 1.0)
        discard;
    // A soft round puff, a little lumpy.
    float shape = (1.0 - r2) * (1.0 - r2);
    shape *= 0.45 + 1.1 * value_noise(input.corner * 1.8 + frac(input.size * 7.31) * 97.0);

    // Fade where the quad cuts into the ground or the sea, rather than
    // showing a hard line there.
    float3 to_camera = g_frame.camera_position.xyz - input.world;
    float view_distance = length(to_camera);
    float3 view_dir = to_camera / view_distance;
    float forward = max(abs(dot(view_dir, g_frame.view[2].xyz)), 1e-3);
    float depth_here = view_distance * forward;
    Texture2D<float> opaque_depth = ResourceDescriptorHeap[p_effects.opaque_depth];
    float scene_depth = linear_depth(opaque_depth[uint2(input.position.xy)]);
    float soft = saturate((scene_depth - depth_here) / max(input.size * 0.5, 0.5));
    if (g_frame.ocean.y > 0.0)
        soft *= saturate((input.world.y - g_frame.ocean.x) / max(input.size * 0.3, 0.3));
    float fade = shape * soft;

    float2 uv = input.position.xy * g_frame.render_size.zw;
    EffectsOut output;
    output.motion = 0.0;
    if (input.color.a > 0.0)
    {
        float alpha = saturate(input.color.a * fade);
        float3 radiance = apply_aerial_perspective(input.color.rgb, uv, view_distance);
        output.color = float4(expose(radiance) * alpha, alpha);
    }
    else
    {
        // Glowing blobs add their light (premultiplied with zero alpha).
        output.color = float4(expose(input.color.rgb * fade), 0.0);
    }
    return output;
}
