// stage ps
// models 4_0 4_1 5_0 5_1
// Differences between neighbours of numbers that are no straight lines.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; float4 b : SV_Target1; float4 c : SV_Target2; };
Out main(Pixel p) {
    float2 k = floor(p.at.xy);
    float4 x = float4(k.x * k.x, k.y * k.y * k.y, k.x * k.y, f[(uint)(k.x + k.y * 3) & 15].x);
    Out r;
    r.a = ddx(x);
    r.b = ddy(x) + -ddx(-x.wzyx);
    r.c = fwidth(x) + saturate(ddy(x));
    return r;
}
