// stage ps
// models 5_0 5_1
// inexact
// The coarse and the fine derivatives. Not exact: WARP gives -0 where there is no difference.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; float4 b : SV_Target1; };

Out main(Pixel p) {
    float2 k = floor(p.at.xy); float x = k.x * k.x * (k.y + 1); Out o; o.a = float4(ddx_fine(x), ddy_fine(x), ddx_coarse(x), ddy_coarse(x));
    o.b = ddx_fine(float4(k, k.yx * k)) + ddy_coarse(float4(k * k, x, 1)); return o;
}
