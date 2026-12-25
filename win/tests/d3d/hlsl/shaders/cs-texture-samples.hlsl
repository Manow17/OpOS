// stage cs
// models 4_0 4_1 5_0 5_1
// Points taken from textures with SampleLevel, SampleGrad and comparisons, at places where a point sampler is exact.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float2 p = (float2(i & 7, i >> 1) + 0.5) / float2(16, 8); PUT(t2.SampleLevel(sp, p, 0)) PUT(t2.SampleLevel(sp, p, 1).zyxw)
    PUT(t2.SampleLevel(sp, p, 0, int2(2, 1))) PUT(t2a.SampleLevel(sp, float3(p, 1), 0)) PUT(t3.SampleLevel(sp, float3(p, 0.4), 0))
    PUT(t1.SampleLevel(sp, p.x, 0)) PUT(tc.SampleLevel(sp, float3(1, p), 0)) PUT(t2.SampleGrad(sp, p, 0, 0)) PUT(td.SampleCmpLevelZero(sc, p, 0.5))
    PUT((uint)(td.SampleLevel(sp, p, 0) > 0.5))
}
