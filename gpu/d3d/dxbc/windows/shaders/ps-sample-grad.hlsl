// stage ps
// models 4_0 4_1 5_0 5_1
// inexact
// Given mips and derivatives in a pixel shader.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; float4 b : SV_Target1; };
Out main(Pixel p) {
    float2 k = floor(p.at.xy), uv = (k + 0.75) / 8;
    Out r;
    r.a = t2.SampleGrad(sl, uv, ddx(uv), ddy(uv) * 2);
    r.b = t2.SampleLevel(sl, uv, k.x) + t2.SampleGrad(sp, uv, float2(0, k.y * 0.125 + 0.03), 0, int2(2, 2));
    return r;
}
