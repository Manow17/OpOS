// stage cs
// models 5_0 5_1
// Gathering with offsets computed in the shader, and with four of them.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float2 uv = float2(i + 0.75, (i >> 1) + 0.25) / float2(16, 8), at8 = float2((i & 7) + 0.25, (i >> 1) + 0.75) / 8;
    int2 by = int2((int)i * 4 - 32, 31 - (int)i * 4);
    PUT(t2.Gather(sp, uv, by))
    PUT(t2.GatherGreen(sl, uv, by.yx))
    PUT(t2a.GatherAlpha(sp, float3(at8, i & 1), by >> 2))
    PUT(t2.GatherRed(sp, uv, int2(0, 0), int2(1, -1), int2(-3, 2), int2(7, -8)))
    PUT(t2.GatherBlue(sp, uv, by, by.yx, by >> 1, -by))
    PUT(td.GatherCmp(sc, uv, 0.5, by))
    PUT(td.GatherCmpRed(sg, uv, i * 0.0625, int2(0, 0), int2(1, 1), by, by >> 1))
    PUT(td.GatherCmpRed(sg, uv, 0.25, int2(31, -32), int2(20, 9), int2(-9, 1), int2(1, 1)))
}
