// stage gs
// models 5_0 5_1
// Points into three streams, each with its own registers and its own number of points.
#include "world.hlsl"
struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct A { float3 a : A; uint b : B; };
struct B { uint4 n : N; float2 p : P; };
struct C { int c : C; };
[maxvertexcount(8)]
void main(point V v[1], uint id : SV_PrimitiveID, inout PointStream<A> s0, inout PointStream<B> s1, inout PointStream<C> s2) {
    A a = { v[0].a.zyx, id };
    B b = { v[0].n ^ id, v[0].p.xw };
    s0.Append(a);
    for (uint i = 0; i < id % 4; i++) {
        b.p += f[i].xy;
        s1.Append(b);
        if (v[0].p.x > 0) {
            C c = { (int)(id * 16 + i) - 100 };
            s2.Append(c);
        }
    }
    a.b = ~id;
    s0.Append(a);
}
