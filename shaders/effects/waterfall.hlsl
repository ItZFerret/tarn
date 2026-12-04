// Draws waterfalls: a ribbon down each fall's center line, facing out from
// the rock (see `waterfall_mesh` in crates/tarn_render/src/effects.rs).
//
// Water goes over the lip as a smooth, glassy sheet. Within a few meters it
// breaks up into aerated white water: streaks and clumps that race down the
// curtain, faster the further they have fallen, with ragged edges where
// spray tears off. The streaks are a pattern laid out not in meters but in
// seconds of travel time since the lip, scrolled with the clock: so they
// stretch as the water speeds up, the way a real curtain does.
//
// The ribbon is blended over the scene (premultiplied alpha) and writes
// depth wherever it is drawn (pixels too faint to matter are discarded).
//
// Root constants: g_root0 = bindless index of the vertex buffer.
#include "effects/effects_common.hlsl"

// Mirrors `FallVertex` in crates/tarn_render/src/effects.rs.
struct FallVertex
{
    float3 position;
    float along;     // meters along the fall from its lip
    float3 normal;   // facing away from the rock
    float across;    // -1 on one edge, 1 on the other
    float fallen;    // meters fallen since the lip
    float remaining; // meters still to fall
    float width;     // meters
    float speed;     // m/s over the lip
};

struct VsOut
{
    float4 position : SV_Position;
    float3 world : WORLD;
    float3 normal : NORMAL;
    float across : ACROSS;
    float fallen : FALLEN;
    float remaining : REMAINING;
    float width : WIDTH;
    float speed : SPEED;
    float4 clip : CLIP;
    float4 prev_clip : PREVCLIP;
};

VsOut vs_main(uint vertex_id : SV_VertexID)
{
    StructuredBuffer<FallVertex> vertices = ResourceDescriptorHeap[g_root0];
    FallVertex vertex = vertices[vertex_id];

    VsOut output;
    output.world = vertex.position;
    output.normal = vertex.normal;
    output.across = vertex.across;
    output.fallen = vertex.fallen;
    output.remaining = vertex.remaining;
    output.width = vertex.width;
    output.speed = vertex.speed;
    output.position = mul(g_frame.view_proj, float4(vertex.position, 1.0));
    output.clip = mul(g_frame.view_proj_no_jitter, float4(vertex.position, 1.0));
    output.prev_clip = mul(g_frame.prev_view_proj_no_jitter, float4(vertex.position, 1.0));
    return output;
}

static const float GRAVITY = 9.81;
// Falling water breaks up into drops that air drag keeps below this.
static const float TERMINAL_SPEED = 26.0;

// Seconds water takes to fall `fallen` meters from a lip it leaves at
// `speed`, ignoring drag.
float travel_time(float fallen, float speed)
{
    return (sqrt(speed * speed + 2.0 * GRAVITY * fallen) - speed) / GRAVITY;
}

EffectsOut ps_main(VsOut input, bool front : SV_IsFrontFace)
{
    float3 to_camera = g_frame.camera_position.xyz - input.world;
    float view_distance = length(to_camera);
    float3 view = to_camera / view_distance;
    // Neighboring vertices can face opposite ways where the curtain turns
    // over the lip: in between, the interpolated normal can vanish.
    float3 normal = safe_normalize(input.normal, view);
    if (dot(normal, view) < 0.0)
        normal = -normal;

    float fallen = max(input.fallen, 0.0);
    float speed = max(input.speed, 0.5);
    float water_speed = min(sqrt(speed * speed + 2.0 * GRAVITY * fallen), TERMINAL_SPEED);
    float lateral = input.across * 0.5 * input.width;

    // The pattern moves down at the water's own speed: lay it out in travel
    // time and scroll it with the clock.
    float flow = travel_time(fallen, speed) - g_frame.time;
    // Streaks: narrow across, long down. Two layers moving at slightly
    // different rates keep the pattern from looking like a rolling texture.
    float streaks = value_fbm(float2(lateral * 1.7, flow * 5.0), 3);
    float clumps = value_fbm(float2(lateral * 0.45 + 13.0, flow * 1.6 * 1.15), 3);
    float churn = value_noise(float2(lateral * 4.0, (fallen - water_speed * g_frame.time) * 0.8));

    // Glassy over the lip, white within a few meters.
    float aeration = 1.0 - exp(-fallen / 5.0);
    // Ragged edges, more so as the curtain spreads and tears.
    float edge = abs(input.across);
    float ragged = value_fbm(float2(sign(input.across) * 5.3 + lateral * 0.2, flow * 3.1), 3);
    float tear = lerp(0.05, 0.6, aeration) * (0.25 + 0.75 * ragged);
    float coverage = 1.0 - smoothstep(1.0 - tear - 0.1, 1.0 - tear * 0.3, edge);
    // Gaps open in the curtain where the clumps thin out, wider further down.
    float thin = smoothstep(0.25, 0.65, clumps + 0.55 - 0.35 * aeration);
    float density = saturate(lerp(0.8, (0.3 + 0.7 * thin) * (0.5 + 0.7 * streaks), aeration));
    // Near the foot the spray and the plunge pool's foam take over.
    density *= lerp(1.0, 0.85, 1.0 - smoothstep(0.0, 4.0, input.remaining));
    float alpha = saturate(coverage * density + 0.2 * churn * aeration * coverage);
    if (alpha < 0.03)
        discard;

    // --- Light ------------------------------------------------------------
    float3 sun = g_frame.sun_direction.xyz;
    float3 origin = offset_ray_origin(input.world, normal) + normal * 0.3;
    float3 sunlight = sun_illuminance(input.world) * effects_sun_visibility(origin, 1.0);
    float3 skylight = sky_irradiance();
    // A falling curtain sits in a notch of the cliff: it sees about half the
    // sky. White water is a thick scattering medium, so light reaches it
    // from behind too.
    float wrap = saturate((dot(normal, sun) + 0.6) / 1.6);
    float3 white = 0.85 * INV_PI * (sunlight * wrap + skylight * 0.5);
    // The glassy sheet reflects the sky and lets the rock show through.
    float3 reflected = sky_radiance(reflect(-view, normal));
    float fresnel = 0.02 + 0.98 * pow5(1.0 - saturate(dot(normal, view)));
    float3 glassy = reflected * fresnel + white * 0.25;
    float whiteness = saturate(aeration * (0.6 + 0.5 * streaks) + 0.3 * churn);
    float3 radiance = lerp(glassy, white * (0.6 + 0.55 * streaks), whiteness);

    float2 uv = input.position.xy * g_frame.render_size.zw;
    radiance = apply_aerial_perspective(radiance, uv, view_distance);

    EffectsOut output;
    output.color = float4(expose(radiance) * alpha, alpha);
    // Where the curtain hides what is behind it, it is what moves there: and
    // what moves is the water, not the ribbon. Motion vectors that follow it
    // down let the upscaler's history track the streaks instead of
    // averaging them into a flat sheet.
    float3 down = safe_normalize(float3(0.0, -1.0, 0.0) + normal * normal.y, float3(0.0, -1.0, 0.0));
    float3 before = input.world - down * water_speed * g_frame.delta_time;
    float4 prev_clip = mul(g_frame.prev_view_proj_no_jitter, float4(before, 1.0));
    output.motion = alpha > 0.5 ? float4(effects_motion(input.clip, prev_clip).xyz, 1.0) : 0.0;
    return output;
}
