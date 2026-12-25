// stage gs
// models 4_0 4_1 5_0 5_1
// Nothing comes out for most primitives.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct O { nointerpolation uint n : N; };

[maxvertexcount(2)]
void main(point V v[1], uint id : SV_PrimitiveID, inout PointStream<O> s) {
    if (id % 5) return; O o; o.n = v[0].n.y; s.Append(o); if (v[0].p.y > 0) { o.n = id; s.Append(o); }
}
