// stage ps
// models 5_0 5_1
// samples 4
// inexact
// Inputs at other places of the pixel. For models up to 5.1 WARP takes a sample's number that is no
// literal for another one, and loses the sign of an offset: neither is asked here.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; float4 b : SV_Target1; float4 c : SV_Target2; float4 d : SV_Target3; };
Out main(Pixel p) {
    int2 k = p.at.xy;
    Out r;
    r.a = EvaluateAttributeAtSample(p.a, 1);
    r.b = EvaluateAttributeSnapped(p.b, k) + EvaluateAttributeSnapped(p.a, int2(0, 7));
    r.c = EvaluateAttributeCentroid(p.a);
    r.d = EvaluateAttributeAtSample(p.b, 2) + EvaluateAttributeAtSample(p.c, 3);
    return r;
}
