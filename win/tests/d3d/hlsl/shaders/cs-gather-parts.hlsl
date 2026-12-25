// stage cs
// models 5_0 5_1
// The gathers of each channel.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float2 p = float2((i & 7) + 1, (i >> 2) + 1) / float2(16, 8); PUT(t2.Gather(sp, p)) PUT(t2.GatherRed(sp, p))
    PUT(t2.GatherGreen(sp, p)) PUT(t2.GatherBlue(sp, p, int2(1, 0))) PUT(t2.GatherAlpha(sp, p)) PUT(td.GatherCmp(sc, p, 0.5)) PUT(tu.GatherRed(sp, p))
    PUT(t2a.GatherGreen(sp, float3(p, 1)))
}
