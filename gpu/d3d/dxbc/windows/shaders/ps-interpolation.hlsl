// stage ps
// models 4_0 4_1 5_0 5_1
// Every mode of interpolation.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; float4 b : SV_Target1; uint4 n : SV_Target2; float4 c : SV_Target3; };
Out main(Pixel p) {
    Out r;
    r.a = p.a; r.b = p.b * 2 + 1; r.n = p.n ^ 5; r.c = p.c.wzyx;
    return r;
}
