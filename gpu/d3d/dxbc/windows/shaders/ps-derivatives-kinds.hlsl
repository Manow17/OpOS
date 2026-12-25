// stage ps
// models 5_0 5_1
// inexact
// Coarse and fine differences; inexact only since WARP makes -0 of fine ones that are 0.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; float4 b : SV_Target1; float4 c : SV_Target2; float4 d : SV_Target3; };
Out main(Pixel p) {
    float2 k = floor(p.at.xy);
    float4 x = float4(k.x * k.x, k.y * k.y * k.y, k.x * k.y, f[(uint)(k.x + k.y * 3) & 15].x);
    Out r;
    r.a = ddx_coarse(x);
    r.b = ddy_coarse(x);
    r.c = ddx_fine(x);
    r.d = ddy_fine(abs(x)) * 2;
    return r;
}
