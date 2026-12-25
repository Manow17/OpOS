// stage hs
// models 5_0 5_1
// Many points in, one out, and constants that depend on none.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct C { float4 sum : SUM; };
struct K { float e[4] : SV_TessFactor; float i[2] : SV_InsideTessFactor; };
K constants() { K k = { 1, 2, 3, 4, 2, 2 }; return k; }

[domain("quad")]
[partitioning("integer")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(1)]
[patchconstantfunc("constants")]
C main(InputPatch<V, 8> v) {
    C c; c.sum = 0; for (uint j = 0; j < 8; j++) c.sum += j & 1 ? v[j].p : v[j].a; return c;
}
