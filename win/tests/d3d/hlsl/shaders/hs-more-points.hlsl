// stage hs
// models 5_0 5_1
// Three points in, six out: the corners and the middles between them.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct C { float3 p : P; uint kind : KIND; };
struct K { float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; };
K constants(uint id : SV_PrimitiveID) { K k; k.e[0] = k.e[1] = k.e[2] = 1 + (id & 1); k.i = 2; return k; }

[domain("tri")]
[partitioning("integer")]
[outputtopology("triangle_ccw")]
[outputcontrolpoints(6)]
[patchconstantfunc("constants")]
C main(InputPatch<V, 3> v, uint i : SV_OutputControlPointID, uint id : SV_PrimitiveID) {
    C c; if (i < 3) { c.p = v[i].p.xyz; c.kind = 0; } else { c.p = (v[i - 3].p.xyz + v[(i - 2) % 3].p.xyz) * 0.5; c.kind = id + 1; } return c;
}
