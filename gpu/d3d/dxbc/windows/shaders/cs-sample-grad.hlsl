// stage cs
// models 4_0 4_1 5_0 5_1
// inexact
// The mip from given derivatives, which here lie a whole number of mips apart.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float2 uv = float2(i + 0.75, (i >> 1) + 0.25) / float2(16, 8);
    float by = 1 << (i & 3);
    PUT(t2.SampleGrad(sp, uv, float2(by / 16, 0), float2(0, by / 8)))
    PUT(t2.SampleGrad(sl, uv, float2(0, by / 8), float2(0.001, 0)))
    PUT(t2.SampleGrad(sp, uv, float2(by / 16, 0), 0, int2(1, 2)))
    PUT(t2a.SampleGrad(sp, float3(uv, 1), float2(by / 8, 0), 0))
    PUT(t3.SampleGrad(sp, float3(uv, 0.25), float3(0, 0, by / 4), 0))
    PUT(t3.SampleGrad(sl, float3(uv, 0.4), 0, float3(by / 8, 0, 0), int3(-1, 0, 1)))
    PUT(tc.SampleGrad(sp, float3(1, uv * 0.5), float3(0, by / 4, 0), 0))
    PUT(float4(t1.SampleGrad(sp, uv.x, by / 16, 0), t1a.SampleGrad(sp, float2(uv.x, 2), 0, by / 16), td.SampleGrad(sl, uv, by / 16, 0), 0))
}
