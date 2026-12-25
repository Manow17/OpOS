// stage vs
// models 5_0 5_1
// Outputs of a struct that goes on from others, made by a method.
#include "world.hlsl"

struct A { float4 p : SV_Position; };
struct B : A { float2 u : U; void set(float4 v, uint i) { p = v; u = float2(i, v.x); } };
struct C : B { nointerpolation uint3 w : W; float4 x : X; };
C main(Vertex v, uint i : SV_VertexID) { C o; o.set(v.p + 1, i); o.w = v.n.xyz; o.x = o.p * o.u.x; return o; }
