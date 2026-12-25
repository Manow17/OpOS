// stage gs
// models 5_0 5_1
// Two streams of points with outputs that share structs, in loops and branches.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct Part { float2 x : X; int y : Y; };
struct A { Part q; float z : Z; };
struct B { float4 w : W; Part q; };

[maxvertexcount(6)]
void main(point V v[1], uint id : SV_PrimitiveID, inout PointStream<A> s, inout PointStream<B> t) {
    Part q; q.x = v[0].p.xy; q.y = id;
    for (uint j = 0; j < 3; j++) {
        if ((id + j) & 1) { A a; a.q = q; a.z = j; s.Append(a); } else { B b; b.w = v[0].a * j; b.q = q; b.q.y += 100; t.Append(b); } q.x += 1;
    }
}
