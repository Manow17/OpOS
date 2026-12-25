// stage ds
// models 5_0 5_1
// inexact
// Constants of a patch of many kinds, read with variable indices.
#include "world.hlsl"

struct C { float4 p : P; };
struct In { float4 x : X; int4 y : Y; };
struct K { float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; In q; float3 t[3] : T; row_major float2x4 m : M; };
struct O { float4 p : SV_Position; float4 a : A; int b : B; };

[domain("tri")]
O main(K k, float3 l : SV_DomainLocation, const OutputPatch<C, 3> c, uint id : SV_PrimitiveID) {
    O o; o.p = 0; for (uint j = 0; j < 3; j++) o.p += c[j].p * l[j]; o.a = float4(k.t[id % 3], k.e[1]); o.a += k.m[1]; o.a.w += k.i + k.q.x.y;
    o.b = k.q.y.z; return o;
}
