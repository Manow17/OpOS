// stage gs
// models 4_0 4_1 5_0 5_1
// The inputs as arrays of parts, and a function that takes all vertices.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct O { float4 p : SV_Position; float4 m : M; uint c : C; };
float4 middle(V v[3]) { return (v[0].p + v[1].p + v[2].p) * 0.25; }
uint most(V v[3]) { uint r = 0; for (uint j = 0; j < 3; j++) r = max(r, v[j].n.x); return r; }

[maxvertexcount(3)]
void main(triangle V v[3], inout TriangleStream<O> s) {
    O o; o.m = middle(v); o.c = most(v); for (uint j = 0; j < 3; j++) { o.p = v[2 - j].p; s.Append(o); }
}
