// stage cs
// models 4_0 4_1 5_0 5_1
// inexact
// Comparisons of texels in the largest mip, one and a mixture of four.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float2 uv = float2(i * 0.0625 + 0.046875, 0.859375 - i * 0.05);
    float r = i * 0.0625;
    PUT(float4(td.SampleCmpLevelZero(sg, uv, 0.5), td.SampleCmpLevelZero(sg, uv, r), td.SampleCmpLevelZero(sg, uv + 1, 1 - r), td.SampleCmpLevelZero(sg, uv, r, int2(3, -4))))
    PUT(float4(td.SampleCmpLevelZero(sc, uv, 0.5), td.SampleCmpLevelZero(sc, uv, r), td.SampleCmpLevelZero(sc, uv - 0.5, r), td.SampleCmpLevelZero(sc, uv, r, int2(-1, 1))))
#if __SHADER_TARGET_MAJOR >= 5 || __SHADER_TARGET_MINOR >= 1
    PUT(float4(t1.SampleCmpLevelZero(sg, uv.x, 0.5), t1.SampleCmpLevelZero(sg, uv.x, r, 2), t1a.SampleCmpLevelZero(sg, float2(uv.x, i % 3), r), t1.SampleCmpLevelZero(sc, uv.x, r)))
#endif
}
