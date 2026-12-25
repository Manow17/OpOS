// stage ds
// models 5_0 5_1
// inexact
#include "world.hlsl"
struct C { float4 p : SV_Position; float3 a : A; uint n : N; };
struct K { float edge[3] : SV_TessFactor; float inside : SV_InsideTessFactor; float3 m : M; int i : I; };
struct O { float4 p : SV_Position; float3 a : A; float inside : INSIDE; uint2 id : ID; };
[domain("tri")]
O main(K k, float3 l : SV_DomainLocation, const OutputPatch<C, 3> c, uint id : SV_PrimitiveID) {
    O o;
    o.p = c[0].p * l.x + c[1].p * l.y + c[2].p * l.z;
    o.a = c[id % 3].a + k.m * k.edge[2] - k.edge[0];
    o.inside = k.inside * l.x;
    o.id = uint2(id, c[2].n + k.i);
    return o;
}
