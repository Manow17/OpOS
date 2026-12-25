// stage ps
// models 5_0 5_1
// inexact
// No mip under a given one, and whether the memory is there.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; float4 b : SV_Target1; float4 c : SV_Target2; uint4 n : SV_Target3; };
Out main(Pixel p) {
    float2 k = floor(p.at.xy), uv = (k + 0.75) / float2(16, 8);
    float least = k.y * 0.5 + 0.1;
    uint s[7];
    Out r;
    r.a = t2.Sample(sl, uv, int2(0, 0), least) + t2.Sample(sp, uv, int2(1, 1), least, s[0]);
    r.b = t2.SampleBias(sl, uv, 0.5, int2(0, 0), 2, s[1]) + t2.SampleGrad(sl, uv, float2(0.0625, 0), 0, int2(-1, 0), least, s[2]);
    r.c = float4(td.SampleCmp(sg, uv, 0.5, int2(0, 0), least, s[3]), td.SampleCmp(sc, uv, 0.5, int2(2, 0), 1), td.SampleCmpLevelZero(sg, uv, 0.5, int2(0, 0), s[4]), 0);
    r.c += tc.Sample(sl, float3(1, uv * 0.25), 1.0, s[5]) + t2a.Sample(sl, float3(uv, 1), int2(0, 0), 0, s[6]);
    r.n = 0;
    [unroll] for (uint j = 0; j < 7; j++) if (CheckAccessFullyMapped(s[j])) r.n.x |= 1u << j;
    return r;
}
