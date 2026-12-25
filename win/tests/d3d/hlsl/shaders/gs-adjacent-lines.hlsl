// stage gs
// models 4_0 4_1 5_0 5_1
// Lines with their neighbours, by a loop over all four.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct O { float4 a : A; float4 b : B; uint c : C; };

[maxvertexcount(2)]
void main(lineadj V v[4], inout LineStream<O> s) {
    O o = (O)0; for (uint j = 0; j < 4; j++) { o.a += v[j].p; o.b = max(o.b, v[j].a); o.c ^= v[j].n[j]; } s.Append(o); o.a = v[3].p - v[0].p;
    o.b = v[2].p - v[1].p; s.Append(o);
}
