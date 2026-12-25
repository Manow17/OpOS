// stage cs
// models 4_0 4_1 5_0 5_1
// inexact
// Mixtures of texels, clamped, wrapped and mirrored.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float2 uv = float2(i * 0.1171875 - 0.5, 1.25 - i * 0.140625);
    PUT(t2.SampleLevel(sl, uv, 0))
    PUT(t2.SampleLevel(st, uv, 0))
    PUT(t2.SampleLevel(sl, uv, i * 0.3))
    PUT(t2.SampleLevel(st, uv, i * 0.25))
    PUT(t2.SampleLevel(sl, uv, 0, int2(-2, 3)))
    PUT(t2a.SampleLevel(sl, float3(uv, i % 3), 0))
    PUT(t2a.SampleLevel(st, float3(uv, 1.25), 0.5))
    PUT(t3.SampleLevel(sl, float3(uv, uv.x + 0.25), 0))
    PUT(t3.SampleLevel(st, float3(uv, 0.375), 1, int3(1, 1, 0)))
    PUT(tc.SampleLevel(sl, float3(uv * 0.5, 1), 0))
    PUT(tc.SampleLevel(st, float3(-1, uv.yx * 0.5), 0.5))
    PUT(float4(t1.SampleLevel(sl, uv.x, 0), t1.SampleLevel(st, uv.x, 1.5), t1a.SampleLevel(sl, float2(uv.x, 2), 1), td.SampleLevel(sl, uv, 0)))
}
