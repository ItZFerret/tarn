// Small math helpers used everywhere.
#ifndef TARN_CORE_MATH_HLSL
#define TARN_CORE_MATH_HLSL

static const float PI = 3.14159265358979;
static const float TAU = 6.28318530717959;
static const float INV_PI = 0.318309886183791;

float pow2(float x) { return x * x; }
float pow5(float x) { float x2 = x * x; return x2 * x2 * x; }
float luminance(float3 color) { return dot(color, float3(0.2126, 0.7152, 0.0722)); }
float max3(float3 v) { return max(v.x, max(v.y, v.z)); }

// Unit vector <-> two numbers in 0..1 (octahedral mapping). This is the normal
// encoding FSR Ray Regeneration expects in the normal_roughness target.
float2 encode_octahedral(float3 n)
{
    n /= abs(n.x) + abs(n.y) + abs(n.z);
    float2 folded = n.z >= 0.0 ? n.xy : (1.0 - abs(n.yx)) * float2(n.x >= 0.0 ? 1.0 : -1.0, n.y >= 0.0 ? 1.0 : -1.0);
    return folded * 0.5 + 0.5;
}

float3 decode_octahedral(float2 encoded)
{
    float2 f = encoded * 2.0 - 1.0;
    float3 n = float3(f.x, f.y, 1.0 - abs(f.x) - abs(f.y));
    float t = saturate(-n.z);
    n.xy += float2(n.x >= 0.0 ? -t : t, n.y >= 0.0 ? -t : t);
    return normalize(n);
}

// Builds two unit vectors perpendicular to n and each other (Duff et al. 2017).
void orthonormal_basis(float3 n, out float3 tangent, out float3 bitangent)
{
    float s = n.z >= 0.0 ? 1.0 : -1.0;
    float a = -1.0 / (s + n.z);
    float b = n.x * n.y * a;
    tangent = float3(1.0 + s * n.x * n.x * a, s * b, -s * n.x);
    bitangent = float3(b, s + n.y * n.y * a, -n.y);
}

// Texture coordinate (0..1, y down) <-> normalized device coordinate (-1..1, y up).
float2 uv_to_ndc(float2 uv) { return float2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0); }
float2 ndc_to_uv(float2 ndc) { return float2(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5); }

float3 srgb_encode(float3 linear_color)
{
    float3 low = linear_color * 12.92;
    float3 high = 1.055 * pow(max(linear_color, 0.0), 1.0 / 2.4) - 0.055;
    return lerp(high, low, step(linear_color, 0.0031308));
}

// --- Random numbers -------------------------------------------------------

// PCG hash: a good, cheap integer hash (Jarzynski & Olano 2020).
uint pcg(uint v)
{
    uint state = v * 747796405u + 2891336453u;
    uint word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// Random numbers in [0, 1) from integer coordinates.
float hash_to_float(uint h) { return (h >> 8) * (1.0 / 16777216.0); }
uint hash3(int3 p) { return pcg(asuint(p.x) + pcg(asuint(p.y) + pcg(asuint(p.z)))); }
uint hash2(int2 p) { return pcg(asuint(p.x) + pcg(asuint(p.y))); }

// Smooth value noise in [0, 1].
float value_noise(float2 p)
{
    int2 cell = int2(floor(p));
    float2 f = p - floor(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    float a = hash_to_float(hash2(cell));
    float b = hash_to_float(hash2(cell + int2(1, 0)));
    float c = hash_to_float(hash2(cell + int2(0, 1)));
    float d = hash_to_float(hash2(cell + int2(1, 1)));
    return lerp(lerp(a, b, u.x), lerp(c, d, u.x), u.y);
}

float value_fbm(float2 p, int octaves)
{
    float sum = 0.0;
    float amplitude = 0.5;
    for (int i = 0; i < octaves; i++)
    {
        sum += value_noise(p) * amplitude;
        p = p * 2.03 + 17.1;
        amplitude *= 0.5;
    }
    return sum / (1.0 - 2.0 * amplitude);
}

// A random-number stream seeded per pixel and per frame.
struct Rng
{
    uint state;
};

Rng rng_init(uint2 pixel, uint frame)
{
    Rng rng;
    rng.state = pcg(pixel.x + pcg(pixel.y + pcg(frame)));
    return rng;
}

float rng_next(inout Rng rng)
{
    rng.state = pcg(rng.state);
    return (rng.state >> 8) * (1.0 / 16777216.0);
}

float2 rng_next2(inout Rng rng)
{
    float a = rng_next(rng);
    float b = rng_next(rng);
    return float2(a, b);
}

#endif
