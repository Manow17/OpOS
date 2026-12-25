// stage cs
// models 4_0 4_1 5_0 5_1
// Single texels by a place, in a chosen mip, of every kind of texture.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float2 uv = float2((int)i - 4.75, i * 0.5 - 1.75) / float2(16, 8), at8 = float2(i + 0.25, (i >> 1) + 0.75) / 8;
    PUT(t2.SampleLevel(sp, uv, 0))
    PUT(t2.SampleLevel(sp, uv, i & 3))
    PUT(t2.SampleLevel(sp, uv, (int)i - 4))
    PUT(t2.SampleLevel(sp, uv, 1, int2(3, -2)))
    PUT(t2a.SampleLevel(sp, float3(at8, i * 0.5 - 0.75), 0))
    PUT(t2a.SampleLevel(sp, float3(at8, 1), 1, int2(-1, 1)))
    PUT(t3.SampleLevel(sp, float3(at8, at8.y), 0))
    PUT(t3.SampleLevel(sp, float3(at8, at8.x), 1, int3(1, 0, -1)))
    PUT(tc.SampleLevel(sp, float3(i & 1 ? 1 : -1, at8 - 1), 0))
    PUT(tc.SampleLevel(sp, float3(at8.x - 1, i & 2 ? 2 : -2, at8.y), i & 1))
    PUT(tc.SampleLevel(sp, float3(at8 * -0.5, i & 4 ? 0.5 : -1), 0))
    PUT(float4(t1.SampleLevel(sp, uv.x, 0), t1.SampleLevel(sp, uv.x, 2), t1.SampleLevel(sp, uv.x, 0, 3), t1a.SampleLevel(sp, float2(uv.x, i % 3), 1)))
    PUT(float4(t1a.SampleLevel(sp, float2(uv.x, i), 0, -5), td.SampleLevel(sp, uv.yx, 0), td.SampleLevel(sp, uv, 4), 0))
#if __SHADER_TARGET_MAJOR >= 5 || __SHADER_TARGET_MINOR >= 1
    PUT(tca.SampleLevel(sp, float4(at8 - 1, i & 2 ? 1 : -1, i & 1), 0))
#endif
}
