// stage ps
// models 4_0 4_1 5_0 5_1
// inexact
// A bias for the mip.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; float4 b : SV_Target1; float4 c : SV_Target2; float4 d : SV_Target3; };
Out main(Pixel p) {
    float2 k = floor(p.at.xy), uv = (k + 0.75) / float2(16, 8);
    Out r;
    r.a = t2.SampleBias(sp, uv, 1);
    r.b = t2.SampleBias(sl, uv, k.x * 0.4) + t2.SampleBias(st, uv, -1, int2(1, 1));
    r.c = t2a.SampleBias(sl, float3(uv, 1), 1) + t3.SampleBias(sp, float3(uv, 0.375), 0.25) + tc.SampleBias(sl, float3(1, uv * 0.25), 1);
    r.d = float4(t1.SampleBias(sp, uv.x, k.y), t1a.SampleBias(sl, float2(uv.x, 1), 2, -1), td.SampleBias(sl, uv, 1), 0);
    return r;
}
