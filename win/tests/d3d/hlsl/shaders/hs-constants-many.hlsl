// stage hs
// models 5_0 5_1
// Constants of every type, arrays and matrices among them, and a struct inside.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct C { float4 p : P; };
struct In { float4 x : X; int4 y : Y; };
struct K { float e[4] : SV_TessFactor; float i[2] : SV_InsideTessFactor; In q; float3 c[2] : CC; row_major float2x4 m : M; uint4 b : BB; };

K constants(InputPatch<V, 4> v, uint id : SV_PrimitiveID) {
    K k; for (uint j = 0; j < 4; j++) k.e[j] = j + 1; k.i[0] = 2; k.i[1] = 3; k.q.x = v[0].p; k.q.y = -(int)id;
    for (j = 0; j < 2; j++) k.c[j] = v[j + 1].p.xyz * (j + 1); k.m = float2x4(v[3].p, v[2].a); k.b = v[id & 3].n.x; return k;
}

[domain("quad")]
[partitioning("integer")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(4)]
[patchconstantfunc("constants")]
C main(InputPatch<V, 4> v, uint i : SV_OutputControlPointID) { C c; c.p = v[3 - i].p; return c; }
