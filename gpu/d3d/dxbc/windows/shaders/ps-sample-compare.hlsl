// stage ps
// models 4_0 4_1 5_0 5_1
// inexact
// Comparisons with the mip that the neighbours choose.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; float4 b : SV_Target1; };
Out main(Pixel p) {
    float2 k = floor(p.at.xy), uv = (k + 0.6875) / 16;
    float d = k.x * 0.125;
    Out r;
    r.a = float4(td.SampleCmp(sg, uv, d), td.SampleCmp(sc, uv, d), td.SampleCmp(sc, uv * 2, 0.5), td.SampleCmp(sg, uv * 4, 0.5, int2(1, -2)));
    r.b = float4(td.SampleCmpLevelZero(sc, uv, d), td.SampleCmpLevelZero(sg, uv, d, int2(-3, 0)), t1.SampleCmp(sg, uv.x, d), 1);
    return r;
}
