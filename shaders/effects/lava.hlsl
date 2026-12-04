// Draws lava lakes and flows (see `lava_mesh` in
// crates/tarn_render/src/effects.rs).
//
// Molten lava skins over at once: what shows is a dark crust of plates,
// glowing through the cracks between them. The plates drift with the flow,
// tear apart where it is fastest and pile up cool and thick at the edges.
// Like the ripples on rivers (water/inland_surface.hlsl), the pattern is
// dragged along by the surface velocity in two copies half a cycle apart, so
// that it never stretches without limit. The melt is a light source in its
// own right, up to a few thousand nits, brighter while a burst is churning
// the lake; the crust is dark basalt lit like any rock.
//
// Root constants: g_root0 = bindless index of the vertex buffer.
#include "effects/effects_common.hlsl"

// Mirrors `LavaVertex` in crates/tarn_render/src/effects.rs.
struct LavaVertex
{
    float3 position;
    float heat;  // 0..1, hottest where it wells up
    float2 flow; // surface velocity, world xz, m/s
    float edge;  // 0 in the middle, 1 at the edge
    float _pad;
};

struct VsOut
{
    float4 position : SV_Position;
    float3 world : WORLD;
    float heat : HEAT;
    float2 flow : FLOW;
    float edge : EDGE;
    float4 clip : CLIP;
    float4 prev_clip : PREVCLIP;
};

VsOut vs_main(uint vertex_id : SV_VertexID)
{
    StructuredBuffer<LavaVertex> vertices = ResourceDescriptorHeap[g_root0];
    LavaVertex vertex = vertices[vertex_id];

    VsOut output;
    output.world = vertex.position;
    output.heat = vertex.heat;
    output.flow = vertex.flow;
    output.edge = vertex.edge;
    output.position = mul(g_frame.view_proj, float4(vertex.position, 1.0));
    output.clip = mul(g_frame.view_proj_no_jitter, float4(vertex.position, 1.0));
    output.prev_clip = mul(g_frame.prev_view_proj_no_jitter, float4(vertex.position, 1.0));
    return output;
}

// Brightest the melt gets, in nits.
static const float MELT_RADIANCE = 9000.0;

// Crust plates: x = distance from a point to the nearest crack (in plate
// widths), y = a random value for the plate it is on.
float2 crust_plates(float2 p)
{
    float2 cell = floor(p);
    float2 f = p - cell;
    float nearest = 8.0, second = 8.0;
    float id = 0.0;
    for (int y = -1; y <= 1; y++)
    {
        for (int x = -1; x <= 1; x++)
        {
            int2 c = int2(cell) + int2(x, y);
            uint h = hash2(c);
            float2 seed = float2(hash_to_float(h), hash_to_float(pcg(h)));
            float2 offset = float2(x, y) + 0.15 + 0.7 * seed - f;
            float d = dot(offset, offset);
            if (d < nearest)
            {
                second = nearest;
                nearest = d;
                id = hash_to_float(pcg(h + 7u));
            }
            else if (d < second)
            {
                second = d;
            }
        }
    }
    return float2(0.5 * (sqrt(second) - sqrt(nearest)), id);
}

// How molten the surface is at `xz` (0 = solid crust, 1 = bare melt), for
// lava `heat` and how fast it is moving.
float melt_at(float2 xz, float heat, float speed)
{
    // Plates ten to twenty meters across, smaller and more broken where it
    // is hot or fast.
    float scale = lerp(0.05, 0.11, saturate(heat * 0.6 + speed * 0.15));
    float2 plates = crust_plates(xz * scale);
    float2 fine = crust_plates(xz * scale * 3.3 + 5.1);
    // Cracks widen where the lava is hottest; some plates have melted
    // through altogether.
    float width = lerp(0.03, 0.12, heat * heat) + 0.05 * saturate(speed * 0.4);
    float crack = 1.0 - smoothstep(0.0, width, plates.x);
    float fine_crack = (1.0 - smoothstep(0.0, width * 0.5, fine.x)) * 0.5;
    float foundered = step(1.0 - 0.12 * heat * heat, plates.y);
    return saturate(max(max(crack, fine_crack * heat), foundered * (0.6 + 0.4 * fine.x)));
}

EffectsOut ps_main(VsOut input)
{
    float3 to_camera = g_frame.camera_position.xyz - input.world;
    float view_distance = length(to_camera);
    float2 xz = input.world.xz;
    float speed = length(input.flow);
    float burst = p_effects.glow.w;
    float heat = saturate(input.heat * (1.0 + 0.25 * burst));

    // Drag the crust along with the flow in two copies half a cycle apart.
    static const float CYCLE = 8.0; // seconds
    float melt = 0.0;
    for (uint copy = 0; copy < 2; copy++)
    {
        float phase = frac(g_frame.time / CYCLE + 0.5 * copy);
        float weight = 1.0 - abs(2.0 * phase - 1.0);
        float2 moved = xz - input.flow * ((phase - 0.5) * CYCLE) + 41.3 * copy;
        melt += melt_at(moved, heat, speed) * weight;
    }
    // Cooler and thicker toward the edges.
    melt *= 1.0 - smoothstep(0.55, 1.0, input.edge);

    // The melt flickers as the skin over it tears and reforms.
    Texture3D<float4> noise = ResourceDescriptorHeap[g_frame.cloud_base_noise];
    float flicker = noise.SampleLevel(g_linear_wrap, float3(xz * 0.07, g_frame.time * 0.05), 0.0).g;
    float temperature = saturate(heat * (0.55 + 0.6 * flicker) * (0.5 + 0.5 * melt));
    float3 emitted = lava_color(temperature) * MELT_RADIANCE * pow(temperature, 2.2) * melt;
    // Even the crust glows a dull red over the hottest lava.
    emitted += lava_color(0.0) * 40.0 * heat * heat * (1.0 - melt);

    // The crust is dark, slightly glassy basalt lit by sun and sky.
    float3 normal = float3(0.0, 1.0, 0.0);
    float3 sun = g_frame.sun_direction.xyz;
    float3 origin = input.world + normal * 0.2;
    float3 sunlight = sun_illuminance(input.world) * effects_sun_visibility(origin, 0.5);
    float3 albedo = float3(0.055, 0.05, 0.048);
    float3 reflected = albedo * INV_PI * (sunlight * saturate(sun.y) + sky_irradiance());
    float3 radiance = reflected * (1.0 - melt) + emitted;

    float2 uv = input.position.xy * g_frame.render_size.zw;
    radiance = apply_aerial_perspective(radiance, uv, view_distance);

    EffectsOut output;
    output.color = float4(expose(radiance), 1.0);
    output.motion = effects_motion(input.clip, input.prev_clip);
    return output;
}
