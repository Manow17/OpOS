// stage ps
// models 4_1 5_0 5_1
// inexact
// The mip that a sample would use.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; float4 b : SV_Target1; };
Out main(Pixel p) {
    float2 k = floor(p.at.xy), uv = k * k.yx * 0.0625;
    Out r;
    r.a = float4(t2.CalculateLevelOfDetail(sl, k / float2(16, 8)), t2.CalculateLevelOfDetail(st, k * 0.5), t2.CalculateLevelOfDetailUnclamped(st, k), t2.CalculateLevelOfDetailUnclamped(sl, k / 64));
    r.b = float4(t2a.CalculateLevelOfDetail(st, k * 0.25), t3.CalculateLevelOfDetailUnclamped(sl, float3(k * 0.25, 0)), tc.CalculateLevelOfDetail(sl, float3(1, k * 0.125 - 0.4375)), t1.CalculateLevelOfDetail(sl, k.y * 0.25));
    return r;
}
