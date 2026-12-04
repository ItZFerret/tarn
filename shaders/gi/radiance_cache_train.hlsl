// Teaches the radiance cache (see gi/radiance_cache.hlsl): traces a sparse
// set of paths from the surfaces on screen, longer than the ones that light
// the frame, and writes a training sample for every surface they visit: its
// description and the light that left it toward the previous surface, after
// bouncing at least once more.
//
// The screen is divided into cells and each thread starts one path from a
// random pixel of its cell, so the samples cover the view evenly.
//
// A path visits up to TRAINING_SURFACES surfaces, the one on screen
// included. Where it runs out, the rest of the light is guessed from the sky
// (ambient_light), and the last surface, whose target would be only that
// guess, is not trained on. The guess is multiplied by every surface's
// albedo along the way, so it matters little to the surfaces before.
#include "geometry/gbuffer_output.hlsl"
#include "lighting/shade_hit.hlsl"
#include "gi/path.hlsl"
#include "gi/radiance_cache.hlsl"

cbuffer Pass : register(b2)
{
    GBufferIndices p_gbuffer;
    uint2 p_cell;  // size of a cell in pixels
    uint2 p_cells; // cells across and down the screen
    RadianceCacheBindings p_cache;
};

static const uint TRAINING_SURFACES = 6;

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= p_cells))
        return;
    // A sequence of its own, so training does not disturb the frame's noise.
    Rng rng = rng_init(id.xy, g_frame.frame_index * 7919u + 104729u);
    uint2 pixel = id.xy * p_cell + uint2(rng_next2(rng) * float2(p_cell));
    pixel = min(pixel, uint2(g_frame.render_size.xy) - 1);

    Surface surface;
    float depth;
    bool valid = load_gbuffer(p_gbuffer, pixel, surface, depth);
    float3 view = normalize(g_frame.camera_position.xyz - surface.position);

    // Per surface visited: the light it sends back along the path by itself
    // (emission and direct light; unused for the first), what the light
    // arriving from the next surface is multiplied by on the way back, its
    // cache albedo, and its training sample's slot.
    float3 emitted[TRAINING_SURFACES];
    float3 carried[TRAINING_SURFACES];
    float3 albedo[TRAINING_SURFACES];
    uint slots[TRAINING_SURFACES];
    uint count = 0;
    // The light leaving the last surface visited after bouncing at least
    // once more.
    float3 tail = 0.0;

    // Every lane runs the loop so the wave operations in
    // write_training_input() see the lanes they expect; lanes without a
    // surface on screen stop at once.
    for (uint v = 0; v < TRAINING_SURFACES; v++)
    {
        bool last = v + 1 == TRAINING_SURFACES;
        uint slot = write_training_input(p_cache, valid && !last, surface, view);
        if (!valid)
            break;
        count = v + 1;
        slots[v] = slot;
        carried[v] = 0.0;
        emitted[v] = v == 0 ? 0.0 : surface.emissive + shade_direct(surface, view, rng);
        albedo[v] = cache_albedo(surface, view);
        float n_dot_v = max(dot(surface.normal, view), 1e-4);
        float3 lobe = specular_albedo_estimate(surface.f0, surface.roughness, n_dot_v);
        if (last)
        {
            tail = surface.diffuse_albedo * ambient_light(surface.normal)
                 + lobe * sky_radiance(reflect(-view, surface.normal));
            break;
        }

        PathBounce next = sample_bounce(surface, view, lobe, rng);
        if (!next.valid)
            break;
        carried[v] = next.weight;
        HitInfo hit = trace_ray(offset_ray_origin(surface.position, surface.geometric_normal), next.direction, 0.0, 1.0e6);
        if (!hit.hit)
        {
            tail = next.weight * sky_radiance(next.direction);
            break;
        }
        surface = surface_from_hit(hit, next.direction, 2.0);
        view = -next.direction;
    }

    // Walk back from the end of the path, gathering the light that leaves
    // each surface after bouncing at least once more.
    float3 bounced = tail;
    for (int j = int(count) - 1; j >= 0; j--)
    {
        if (slots[j] != INVALID_INDEX)
            write_cache_target(p_cache, slots[j], bounced, albedo[j]);
        if (j > 0)
            bounced = carried[j - 1] * (emitted[j] + bounced);
    }
}
