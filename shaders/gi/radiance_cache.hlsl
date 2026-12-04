// The shader side of AMD FSR Radiance Caching: a small neural network that
// learns, while the game runs, how much light leaves each point of the scene
// toward each direction. Mirrors crates/tarn_render/src/radiance_cache.rs.
//
// Each frame:
//
//   1. lighting/trace.hlsl ends its paths early and, where a path ends,
//      writes a query (the point, its normal, the direction the path came
//      from, its albedo and roughness) instead of estimating the rest of the
//      light there. It remembers per pixel which query it wrote and what the
//      answer must be multiplied by.
//   2. gi/radiance_cache_train.hlsl traces a few longer paths and writes, for
//      each surface they visit, the same description plus the light the path
//      measured leaving it: the training samples.
//   3. The SDK answers the queries with what it learned so far, then learns
//      from the new samples.
//   4. gi/radiance_cache_resolve.hlsl adds the answers to the traced light.
//
// The cache stores light that has bounced at least once more before leaving
// a point. Light arriving straight from the sun and local lights is still
// traced at every point, because the cache would blur its sharp shadows.
//
// Radiance is stored exposed (see expose() in core/frame.hlsl) and divided by
// the surface's albedo, so the network sees values around 1 and does not have
// to learn texture detail; the albedo is multiplied back in afterwards.
//
// Records go to 32-bit "staging" textures laid out like the SDK's buffers;
// see crates/tarn_fsr/src/radiance_cache.rs for why.
#ifndef TARN_GI_RADIANCE_CACHE_HLSL
#define TARN_GI_RADIANCE_CACHE_HLSL

#include "core/frame.hlsl"
#include "core/brdf.hlsl"

// Mirrors `CacheBindings` in crates/tarn_render/src/radiance_cache.rs.
struct RadianceCacheBindings
{
    uint enabled;          // 0 when the cache is off; nothing below is used then
    uint queries;          // RWTexture2D<uint>, query records
    uint training_inputs;  // RWTexture2D<uint>, training sample descriptions
    uint training_targets; // RWTexture2D<uint>, the light measured for each
    uint counters;         // RWTexture2D<uint>, x = 0: queries written, x = 1: training samples written
    uint max_queries;
    uint max_training;
    uint pad0;
    float4 box_min;        // xyz = lowest corner of the box the cache covers (m)
    float4 box_inv_size;   // xyz = 1 / the box's size along each axis (1/m)
};

// Width of a staging texture in 32-bit texels. Word i of the buffer the
// texture stands for is texel (i % STAGING_ROW, i / STAGING_ROW).
static const uint STAGING_ROW = 16384;
// Words in a query or training input record (the SDK's CacheInput) and in a
// prediction or target (CacheOutput).
static const uint CACHE_INPUT_WORDS = 11;
static const uint CACHE_OUTPUT_WORDS = 3;

// A path is handed to the cache once the area it could have reached has
// spread to this fraction of the area a pixel covers at the first surface:
// from there on, the cache's blur is no coarser than what the path itself
// would have averaged over. AMD's guide suggests 0.01.
static const float CACHE_SPREAD_THRESHOLD = 0.01;

// Training targets are cut off at this exposed radiance (after dividing by
// the albedo): rare, very bright samples would make the network flicker.
static const float CACHE_TARGET_LIMIT = 16.0;

// The cache's albedo for a surface seen from `view`: what its prediction is
// multiplied by, and what training targets are divided by. Both lobes count,
// so metals (no diffuse albedo) are handled too. Kept away from 0 so that
// dividing by it stays finite.
float3 cache_albedo(Surface surface, float3 view)
{
    float n_dot_v = max(dot(surface.normal, view), 1e-4);
    float3 lobe = specular_albedo_estimate(surface.f0, surface.roughness, n_dot_v);
    return clamp(surface.diffuse_albedo + lobe, 0.02, 1.0);
}

// How much of the image plane one pixel's first surface stands for, as a
// solid-angle footprint (AMD's "camera vertex spread"). `distance` is from
// the camera to the surface; `cosine` is between the view direction and the
// surface normal.
float camera_spread(float distance, float cosine)
{
    return distance * distance / (4.0 * PI * max(cosine, 0.05));
}

// The square root of the area a path segment of `length` could have reached,
// given the density `pdf` of the direction it took and the cosine at the
// surface it hit. Summed along a path and squared, it is compared with
// camera_spread() to decide when to stop.
float segment_spread(float length, float pdf, float cosine)
{
    return sqrt(length * length / max(pdf * max(cosine, 0.05), 1e-6));
}

// Maps a unit vector to two numbers in [0, 1]: the polar angle about +z
// (warped by square roots so both poles keep precision) and the azimuth.
// The encoding AMD's sample uses.
float2 encode_cache_direction(float3 d)
{
    float theta = acos(clamp(d.z, -1.0, 1.0)) / (0.5 * PI);
    theta = theta < 1.0 ? sqrt(theta) : 2.0 - sqrt(2.0 - theta);
    return float2(theta * 0.5, atan2(d.y, d.x) / TAU + 0.5);
}

// Where `position` lies in the cache's box, from 0 to 1 along each axis.
float3 cache_box_coordinates(RadianceCacheBindings cache, float3 position)
{
    return (position - cache.box_min.xyz) * cache.box_inv_size.xyz;
}

bool inside_cache_box(RadianceCacheBindings cache, float3 position)
{
    float3 p = cache_box_coordinates(cache, position);
    return all(p >= 0.0) && all(p <= 1.0);
}

void staging_store(RWTexture2D<uint> staging, uint word, uint value)
{
    staging[uint2(word % STAGING_ROW, word / STAGING_ROW)] = value;
}

uint staging_load(Texture2D<uint> staging, uint word)
{
    return staging[uint2(word % STAGING_ROW, word / STAGING_ROW)];
}

// Writes the SDK's description of `surface`, seen from `view`, as record
// `slot` of `staging`.
void write_cache_input(RWTexture2D<uint> staging, RadianceCacheBindings cache, uint slot, Surface surface, float3 view)
{
    // A margin of 5% around the box, as in AMD's sample, keeps points on its
    // faces away from the edge of the network's input range.
    float3 position = (cache_box_coordinates(cache, surface.position) - 0.5) / 1.05 + 0.5;
    float2 normal = encode_cache_direction(surface.normal);
    float2 direction = encode_cache_direction(view);
    float3 albedo = cache_albedo(surface, view);
    float words[CACHE_INPUT_WORDS] = {
        position.x, position.y, position.z,
        normal.x, normal.y,
        direction.x, direction.y,
        albedo.x, albedo.y, albedo.z,
        surface.roughness,
    };
    uint base = slot * CACHE_INPUT_WORDS;
    [unroll] for (uint i = 0; i < CACHE_INPUT_WORDS; i++)
        staging_store(staging, base + i, asuint(words[i]));
}

void write_cache_output(RWTexture2D<uint> staging, uint slot, float3 radiance)
{
    uint base = slot * CACHE_OUTPUT_WORDS;
    staging_store(staging, base + 0, asuint(radiance.x));
    staging_store(staging, base + 1, asuint(radiance.y));
    staging_store(staging, base + 2, asuint(radiance.z));
}

float3 read_cache_output(Texture2D<uint> staging, uint slot)
{
    uint base = slot * CACHE_OUTPUT_WORDS;
    return float3(asfloat(staging_load(staging, base + 0)),
                  asfloat(staging_load(staging, base + 1)),
                  asfloat(staging_load(staging, base + 2)));
}

// Reserves `count` consecutive records in the list counted by
// counters[counter] and returns the first. One atomic per wave instead of
// one per thread: the lanes asking at the same time share it.
uint reserve_records(RWTexture2D<uint> counters, uint counter, uint count)
{
    uint total = WaveActiveSum(count);
    uint base = 0;
    if (total > 0 && WaveIsFirstLane())
        InterlockedAdd(counters[uint2(counter, 0)], total, base);
    return WaveReadLaneFirst(base) + WavePrefixSum(count);
}

// Writes a query for the light leaving `surface` toward `view` and returns
// its slot, or INVALID_INDEX when the point lies outside the cache's box or
// the frame's queries are used up. Every lane that reaches this must call it
// (it uses wave operations), even those with nothing to ask (`ask` false).
uint write_cache_query(RadianceCacheBindings cache, bool ask, Surface surface, float3 view)
{
    ask = ask && inside_cache_box(cache, surface.position);
    RWTexture2D<uint> counters = ResourceDescriptorHeap[cache.counters];
    uint slot = reserve_records(counters, 0, ask ? 1 : 0);
    if (!ask || slot >= cache.max_queries)
        return INVALID_INDEX;
    RWTexture2D<uint> queries = ResourceDescriptorHeap[cache.queries];
    write_cache_input(queries, cache, slot, surface, view);
    return slot;
}

// Like write_cache_query(), but for a training sample: its target is written
// later with write_cache_target().
uint write_training_input(RadianceCacheBindings cache, bool train, Surface surface, float3 view)
{
    train = train && inside_cache_box(cache, surface.position);
    RWTexture2D<uint> counters = ResourceDescriptorHeap[cache.counters];
    uint slot = reserve_records(counters, 1, train ? 1 : 0);
    if (!train || slot >= cache.max_training)
        return INVALID_INDEX;
    RWTexture2D<uint> inputs = ResourceDescriptorHeap[cache.training_inputs];
    write_cache_input(inputs, cache, slot, surface, view);
    return slot;
}

// Writes the training target for `slot`: `radiance` (in nits, as traced)
// leaving a surface whose cache_albedo() is `albedo`.
void write_cache_target(RadianceCacheBindings cache, uint slot, float3 radiance, float3 albedo)
{
    float3 target = radiance * g_frame.exposure / albedo;
    // Cut off by the brightest channel so the color is kept.
    float peak = max3(target);
    if (peak > CACHE_TARGET_LIMIT)
        target *= CACHE_TARGET_LIMIT / peak;
    if (any(isnan(target)) || any(isinf(target)))
        target = 0.0;
    RWTexture2D<uint> targets = ResourceDescriptorHeap[cache.training_targets];
    write_cache_output(targets, slot, max(target, 0.0));
}

#endif
