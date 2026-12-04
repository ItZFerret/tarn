// Generates the two tiling 3D noise textures that give clouds their shape,
// following Andrew Schneider's "Nubis" cloud system (Guerrilla Games).
//
//   base (128^3)   r = "Perlin-Worley": smooth billows with cauliflower
//                      bumps; g, b, a = Worley noise at rising frequencies
//   detail (32^3)  r, g, b = Worley noise at rising frequencies, used to
//                      erode the edges of the base shape into wisps
//
// Worley (cellular) noise is the distance to the nearest of a set of random
// points; inverted, it looks like packed bubbles, which is what the tops of
// cumulus clouds look like. Both textures repeat seamlessly in every axis.
#include "core/bindings.hlsl"
#include "core/math.hlsl"

cbuffer Pass : register(b2)
{
    uint p_output; // RWTexture3D<float4>
    uint p_size;   // texels per side
    uint p_detail; // 0 = base texture, 1 = detail texture
    uint p_pad;
};

float3 hash33(int3 p)
{
    uint3 v = uint3(p);
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> 16;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return float3(v >> 8) * (1.0 / 16777216.0);
}

int3 wrap(int3 cell, int period)
{
    return ((cell % period) + period) % period;
}

// Inverted Worley noise with `frequency` cells across the texture.
float worley(float3 uvw, int frequency)
{
    float3 p = uvw * frequency;
    int3 cell = int3(floor(p));
    float3 f = p - cell;
    float nearest = 1.0e9;
    for (int z = -1; z <= 1; z++)
        for (int y = -1; y <= 1; y++)
            for (int x = -1; x <= 1; x++)
            {
                int3 offset = int3(x, y, z);
                float3 feature = hash33(wrap(cell + offset, frequency)) + offset;
                float3 d = feature - f;
                nearest = min(nearest, dot(d, d));
            }
    return 1.0 - saturate(sqrt(nearest));
}

float worley_fbm(float3 uvw, int frequency)
{
    return worley(uvw, frequency) * 0.625 + worley(uvw, frequency * 2) * 0.25 + worley(uvw, frequency * 4) * 0.125;
}

// Tiling gradient (Perlin) noise in about -1..1.
float gradient_noise(float3 uvw, int frequency)
{
    float3 p = uvw * frequency;
    int3 cell = int3(floor(p));
    float3 f = p - cell;
    float3 u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    float result = 0.0;
    for (int i = 0; i < 8; i++)
    {
        int3 corner = int3(i & 1, (i >> 1) & 1, (i >> 2) & 1);
        float3 gradient = normalize(hash33(wrap(cell + corner, frequency)) * 2.0 - 1.0);
        float3 weight = lerp(1.0 - u, u, float3(corner));
        result += dot(gradient, f - corner) * weight.x * weight.y * weight.z;
    }
    return result * 1.5;
}

float perlin_fbm(float3 uvw, int frequency, int octaves)
{
    float sum = 0.0;
    float amplitude = 1.0;
    float total = 0.0;
    for (int i = 0; i < octaves; i++)
    {
        sum += gradient_noise(uvw, frequency) * amplitude;
        total += amplitude;
        amplitude *= 0.5;
        frequency *= 2;
    }
    return sum / total;
}

float remap(float value, float low, float high, float new_low, float new_high)
{
    return new_low + (value - low) / (high - low) * (new_high - new_low);
}

[numthreads(4, 4, 4)]
void main(uint3 id : SV_DispatchThreadID)
{
    RWTexture3D<float4> output = ResourceDescriptorHeap[p_output];
    float3 uvw = (id + 0.5) / p_size;
    if (p_detail != 0)
    {
        output[id] = float4(worley_fbm(uvw, 2), worley_fbm(uvw, 4), worley_fbm(uvw, 8), 1.0);
        return;
    }
    float perlin = saturate(perlin_fbm(uvw, 4, 6) * 0.5 + 0.5);
    float3 cells = float3(worley_fbm(uvw, 4), worley_fbm(uvw, 8), worley_fbm(uvw, 16));
    // Billowy Perlin noise "dilated" by Worley noise so it has round bumps.
    float perlin_worley = saturate(remap(perlin, 0.0, 1.0, cells.x * 0.6, 1.0));
    output[id] = float4(perlin_worley, cells);
}
