// stage ds
// models 5_0 5_1
// inexact
// A line, moved by a texture; its last control point is not looked at.
#include "world.hlsl"
struct C { float4 p : P; uint4 n : N; };
struct K { float edge[2] : SV_TessFactor; };
struct O { float4 p : SV_Position; nointerpolation uint n : N; };
[domain("isoline")]
O main(K k, float2 l : SV_DomainLocation, const OutputPatch<C, 4> c, uint id : SV_PrimitiveID) {
    O o;
    o.p = lerp(c[0].p, c[2].p, l.x) + t2a.SampleLevel(sp, float3(l, id % 3), 0) * k.edge[1];
    o.n = c[id & 1].n[id & 3];
    return o;
}
