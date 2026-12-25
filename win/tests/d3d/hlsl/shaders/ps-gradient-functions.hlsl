// stage ps
// models 4_0 4_1 5_0 5_1
// Derivatives in functions, in loops that are unrolled, and of matrices and vectors.
#include "world.hlsl"

float2 both(float v) { return float2(ddx(v), ddy(v)); }
float sum(float2 v) { return v.x + v.y; }
struct Out { float4 a : SV_Target0; float4 b : SV_Target1; };

Out main(Pixel p) {
    float2 k = floor(p.at.xy); Out o; o.a = float4(both(k.x * k.y), both(sum(both(k.y * k.y)) * k.x)); o.b = 0;
    for (uint j = 0; j < 3; j++) o.b[j] = ddx(k.x * k.x * j) + ddy(k.y * (j + 1)); float2x2 m = float2x2(k, k * k);
    o.b.w = determinant(ddx(m)) + ddx(ddy(k.x * k.y)); return o;
}
