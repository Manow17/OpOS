// stage cs
// models 4_1 5_0 5_1
// Four texels around a place, away from where the choice of four would change.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float2 uv = float2(i + 0.75, (i >> 1) + 0.25) / float2(16, 8), at8 = float2((i & 7) + 0.25, (i >> 1) + 0.75) / 8;
    PUT(t2.Gather(sp, uv))
    PUT(t2.Gather(sl, uv, int2(3, -2)))
    PUT(t2.Gather(st, uv + float2(1, 2)))
    PUT(tc.Gather(sp, float3(1, at8 * 0.5 - 0.25)))
    PUT(tca.Gather(sp, float4(at8.x * 0.5 - 0.25, -2, at8.y * 0.5 - 0.25, i & 1)))
    PUT(t2a.Gather(sl, float3(at8, i % 3)))
#if __SHADER_TARGET_MAJOR >= 5
    PUT(t2.GatherRed(sp, uv))
    PUT(t2.GatherGreen(sp, uv))
    PUT(t2.GatherBlue(sl, uv, int2(-8, 7)))
    PUT(t2.GatherAlpha(st, uv).wzyx)
    PUT(t2a.GatherBlue(sp, float3(at8, 1), int2(1, 1)))
    PUT(asfloat(tu.GatherGreen(sp, at8)))
    PUT(ti.GatherAlpha(sp, at8))
    PUT(td.Gather(sl, float2(i + 0.75, 3.75) / 16))
    PUT(tc.GatherGreen(sp, float3(at8 * 0.5 - 0.25, -1)))
#endif
}
