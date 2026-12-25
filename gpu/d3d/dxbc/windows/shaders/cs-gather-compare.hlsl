// stage cs
// models 5_0 5_1
// Four comparisons.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float2 uv = float2(i + 0.75, 15.25 - i) / 16;
    PUT(td.GatherCmp(sc, uv, 0.5))
    PUT(td.GatherCmp(sg, uv, 0.5))
    PUT(td.GatherCmp(sc, uv, i * 0.0625))
    PUT(td.GatherCmp(sg, uv, td.Load(int3(i, 3, 0)), int2(2, -3)))
    PUT(td.GatherCmpRed(sc, uv + 0.5, 0.3).wzyx)
}
