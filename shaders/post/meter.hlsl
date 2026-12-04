// The light meter for automatic exposure. Measures how bright the frame is
// (the average of the logarithm of luminance, which matches how brightness
// is perceived, with the middle of the frame counting most) and writes one
// number. The renderer reads it back and eases the exposure toward it, like
// eyes adjusting.
#include "core/frame.hlsl"

cbuffer Pass : register(b2)
{
    uint p_input;  // Texture2D<float4>, a small blurred copy of the exposed frame
    uint p_output; // RWStructuredBuffer<float>: [0] = average scene luminance in nits
    uint p_pad0;
    uint p_pad1;
};

[numthreads(1, 1, 1)]
void main()
{
    Texture2D<float4> input = ResourceDescriptorHeap[p_input];
    RWStructuredBuffer<float> output = ResourceDescriptorHeap[p_output];
    const int WIDTH = 32;
    const int HEIGHT = 18;
    float sum = 0.0;
    float weights = 0.0;
    for (int y = 0; y < HEIGHT; y++)
    {
        for (int x = 0; x < WIDTH; x++)
        {
            float2 uv = (float2(x, y) + 0.5) / float2(WIDTH, HEIGHT);
            // The input holds radiance times this frame's exposure.
            float nits = luminance(input.SampleLevel(g_linear_clamp, uv, 0.0).rgb) / g_frame.exposure;
            float2 centered = uv * 2.0 - 1.0;
            float weight = 1.0 - 0.6 * saturate(dot(centered, centered));
            sum += log2(max(nits, 1e-3)) * weight;
            weights += weight;
        }
    }
    output[0] = exp2(sum / weights);
}
