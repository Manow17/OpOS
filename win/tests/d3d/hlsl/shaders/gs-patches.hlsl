// stage gs
// models 5_0 5_1
// A patch of control points as the input of a geometry shader.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct O { float4 a : A; uint n : N; };

[maxvertexcount(2)]
void main(InputPatch<V, 5> v, uint id : SV_PrimitiveID, inout PointStream<O> s) {
    O o; o.a = 0; o.n = id; for (uint j = 0; j < 5; j++) o.a += v[j].p * (j + 1); s.Append(o); o.a = v[id % 5].a; o.n = v[(id + 1) % 5].n.y;
    s.Append(o);
}
