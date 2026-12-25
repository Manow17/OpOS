// stage cs
// models 5_0 5_1
// inexact
// Samples that also tell whether the memory is there; it is.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float2 uv = float2(i + 0.75, (i >> 1) + 0.25) / float2(16, 8);
    int2 by = int2(i, -(int)i);
    uint s, all = 0, k = 0;
#define SEEN all |= CheckAccessFullyMapped(s) ? 1u << k : 0; k++;
    PUT(t2.SampleLevel(sl, uv, 1, int2(0, 0), s)) SEEN
    PUT(t2.SampleLevel(sp, uv, 0, int2(1, 2), s)) SEEN
    PUT(t2.SampleGrad(sp, uv, float2(0.125, 0), 0, int2(0, 0), 2, s)) SEEN
    PUT(tc.SampleLevel(sp, float3(1, uv * 0.5), 0, s)) SEEN
    PUT(t2.Gather(sp, uv, int2(0, 0), s)) SEEN
    PUT(t2.GatherGreen(sp, uv, by, s)) SEEN
    PUT(td.GatherCmp(sc, uv, 0.5, int2(1, 0), s)) SEEN
    PUT(td.GatherCmpRed(sg, uv, 0.5, by, s)) SEEN
    PUT(float4(td.SampleCmpLevelZero(sc, uv, 0.5, int2(0, 0), s), 0, 0, 0)) SEEN
    PUT(t2.GatherBlue(sp, uv, by, by.yx, 0, 1, s)) SEEN
    PUT(uint4(all, k, 0, 0))
}
