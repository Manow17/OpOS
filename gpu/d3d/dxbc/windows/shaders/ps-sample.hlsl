// stage ps
// models 4_0 4_1 5_0 5_1
// inexact
// Textures at a place whose neighbours choose the mip.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; float4 b : SV_Target1; float4 c : SV_Target2; float4 d : SV_Target3; };
Out main(Pixel p) {
    float2 k = floor(p.at.xy), uv = (k * 2 + 0.75) / float2(16, 8);
    Out r;
    r.a = t2.Sample(sp, uv);
    r.b = t2.Sample(sl, uv * 0.5 + 0.1) + t2.Sample(st, uv, int2(3, -5));
    r.c = t2a.Sample(sl, float3(uv, k.y)) + t3.Sample(sp, float3(uv, k.x * 0.25 + 0.125), int3(1, 0, 0)) + tc.Sample(sl, float3(1, uv * 0.25));
    r.d = float4(t1.Sample(sp, uv.x), t1a.Sample(sl, float2(uv.x, k.y), 2), td.Sample(sl, uv), 0);
    return r;
}
