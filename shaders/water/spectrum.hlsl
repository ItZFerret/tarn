// The ocean's wave spectrum.
//
// Compiled twice:
//   SPECTRUM_INIT    once per sea state: for every wave (a direction and a
//                    wavelength, i.e. a point k in the frequency plane), how
//                    tall it is, with a random phase. Uses the JONSWAP
//                    spectrum, an empirical fit to North Sea measurements
//                    that gives wave energy from wind speed and fetch (how
//                    far the wind has blown over open water).
//   (otherwise)      every frame: advances each wave to the current time and
//                    writes the frequency-domain form of the surface's
//                    displacement and slopes, ready for the inverse FFT.
#include "core/bindings.hlsl"
#include "core/math.hlsl"

cbuffer Pass : register(b2)
{
    uint p_initial;        // (RW)Texture2D<float4>: xy = h0(k), zw = conj(h0(-k))
    uint p_out_a;          // RWTexture2D<float4>: packed displacement spectra
    uint p_out_b;          // RWTexture2D<float4>: packed slope spectra
    uint p_size;           // texels per side
    float p_length;        // tile size in meters
    float p_time;          // seconds
    float p_k_min;         // this cascade handles wave numbers in [k_min, k_max)
    float p_k_max;
    float p_wind_speed;    // m/s, 10 m above the surface
    float p_wind_angle;    // radians, direction the wind blows toward
    float p_fetch;         // meters
    float p_seed;
};

static const float GRAVITY = 9.81;

float2 complex_multiply(float2 a, float2 b)
{
    return float2(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}

float2 wave_vector(int2 index)
{
    return TAU * float2(index - int(p_size / 2)) / p_length;
}

#ifdef SPECTRUM_INIT

// Energy per unit angular frequency (m^2 s).
float jonswap(float omega)
{
    float alpha = 0.076 * pow(p_wind_speed * p_wind_speed / (p_fetch * GRAVITY), 0.22);
    float peak = 22.0 * pow(GRAVITY * GRAVITY / (p_wind_speed * p_fetch), 1.0 / 3.0);
    float sigma = omega <= peak ? 0.07 : 0.09;
    float r = exp(-(omega - peak) * (omega - peak) / (2.0 * sigma * sigma * peak * peak));
    return alpha * GRAVITY * GRAVITY / pow(omega, 5.0) * exp(-1.25 * pow(peak / omega, 4.0)) * pow(3.3, r);
}

// How wave energy is spread over direction: mostly downwind, with a little
// going the other way (which is what makes the surface shimmer rather than
// march in lockstep).
float directional_spread(float angle, float omega)
{
    float peak = 22.0 * pow(GRAVITY * GRAVITY / (p_wind_speed * p_fetch), 1.0 / 3.0);
    // Long waves near the peak are well aligned; short ones scatter.
    float sharpness = lerp(1.0, 5.0, saturate(1.6 - 0.6 * omega / peak));
    float c = cos((angle - p_wind_angle) * 0.5);
    float forward = pow(abs(c), 2.0 * sharpness);
    // Normalization of cos^(2s)(theta / 2) over the circle, approximated.
    float norm = sqrt(sharpness) / (2.0 * sqrt(PI)) * (1.0 + 0.11 / sharpness);
    return forward * norm * 0.97 + 0.03 / TAU;
}

// Two independent normally distributed numbers.
float2 gaussian(uint2 index, uint salt)
{
    uint a = pcg(index.x + pcg(index.y + pcg(salt + uint(p_seed))));
    uint b = pcg(a);
    float u1 = max((a >> 8) * (1.0 / 16777216.0), 1e-7);
    float u2 = (b >> 8) * (1.0 / 16777216.0);
    float radius = sqrt(-2.0 * log(u1));
    return radius * float2(cos(TAU * u2), sin(TAU * u2));
}

float2 initial_amplitude(int2 index)
{
    float2 k = wave_vector(index);
    float magnitude = length(k);
    if (magnitude < p_k_min || magnitude >= p_k_max || magnitude < 1e-6)
        return 0.0;
    float omega = sqrt(GRAVITY * magnitude);
    float d_omega_dk = GRAVITY / (2.0 * omega);
    float dk = TAU / p_length;
    float energy = jonswap(omega) * directional_spread(atan2(k.y, k.x), omega) * d_omega_dk / magnitude;
    // Ripples shorter than a couple of centimeters are damped by viscosity.
    energy *= exp(-magnitude * magnitude * 0.0004);
    // A wave of amplitude A appears in the transform as two coefficients of
    // A / 2 (at k and at -k), hence the half.
    return gaussian(uint2(index), 0) * sqrt(energy * dk * dk) * 0.5;
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    RWTexture2D<float4> initial = ResourceDescriptorHeap[p_initial];
    int2 index = id.xy;
    int2 mirrored = int2(p_size, p_size) - index;
    float2 h0 = initial_amplitude(index);
    float2 h0_mirrored = 0.0;
    if (all(mirrored < int2(p_size, p_size)))
        h0_mirrored = initial_amplitude(mirrored);
    initial[id.xy] = float4(h0, h0_mirrored.x, -h0_mirrored.y);
}

#else

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    Texture2D<float4> initial = ResourceDescriptorHeap[p_initial];
    RWTexture2D<float4> out_a = ResourceDescriptorHeap[p_out_a];
    RWTexture2D<float4> out_b = ResourceDescriptorHeap[p_out_b];

    float2 k = wave_vector(id.xy);
    float magnitude = max(length(k), 1e-6);
    // Deep-water waves: longer waves travel faster. The negative sign makes
    // the wave at k travel toward +k, the way the wind pushes it.
    float phase = sqrt(GRAVITY * magnitude) * p_time;
    float2 rotation = float2(cos(phase), -sin(phase));
    float4 h0 = initial[id.xy];
    // The wave and its mirror image travelling the other way; together they
    // keep the surface real-valued.
    float2 h = complex_multiply(h0.xy, rotation) + complex_multiply(h0.zw, float2(rotation.x, -rotation.y));
    float2 ih = float2(-h.y, h.x);

    float2 dx = ih * (k.x / magnitude);        // horizontal displacement along x
    float2 dy = h;                             // height
    float2 dz = ih * (k.y / magnitude);        // horizontal displacement along z
    float2 dy_dx = ih * k.x;                   // slope along x
    float2 dy_dz = ih * k.y;                   // slope along z
    float2 dx_dx = -h * (k.x * k.x / magnitude);
    float2 dz_dz = -h * (k.y * k.y / magnitude);
    float2 dx_dz = -h * (k.x * k.y / magnitude);

    // Each result is real after the inverse FFT, so two of them share one
    // complex number: (first) + i (second).
    out_a[id.xy] = float4(dx + float2(-dy.y, dy.x), dz + float2(-dx_dz.y, dx_dz.x));
    out_b[id.xy] = float4(dy_dx + float2(-dy_dz.y, dy_dz.x), dx_dx + float2(-dz_dz.y, dz_dz.x));
}

#endif
