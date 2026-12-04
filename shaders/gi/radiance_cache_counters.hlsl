// Turns the radiance cache's counters into what the SDK reads, and starts
// the next frame's count. See gi/radiance_cache.hlsl.
//
// The trace and training passes count every record they tried to reserve,
// including those that did not fit, so the counts can exceed the space
// there is. The SDK must see at most the number of records written.
#include "core/bindings.hlsl"

cbuffer Pass : register(b2)
{
    uint p_counters;     // RWTexture2D<uint>, what the passes counted: x = 0 queries, x = 1 training samples
    uint p_sdk_counters; // RWTexture2D<uint>, the same, capped, for the SDK
    uint p_max_queries;
    uint p_max_training;
    uint p_clear;        // 1: only set every count to zero (the first frame)
    uint p_pad0;
    uint p_pad1;
    uint p_pad2;
};

[numthreads(1, 1, 1)]
void main()
{
    RWTexture2D<uint> counters = ResourceDescriptorHeap[p_counters];
    RWTexture2D<uint> sdk_counters = ResourceDescriptorHeap[p_sdk_counters];
    uint queries = p_clear != 0 ? 0 : min(counters[uint2(0, 0)], p_max_queries);
    uint training = p_clear != 0 ? 0 : min(counters[uint2(1, 0)], p_max_training);
    sdk_counters[uint2(0, 0)] = queries;
    sdk_counters[uint2(1, 0)] = training;
    counters[uint2(0, 0)] = 0;
    counters[uint2(1, 0)] = 0;
}
