// stage gs
// models 4_0 4_1 5_0 5_1
// Returns before anything, and between vertices.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct O { float4 a : A; };

[maxvertexcount(3)]
void main(triangle V v[3], uint id : SV_PrimitiveID, inout PointStream<O> s) {
    if (id == 1) return; O o; o.a = v[0].p; s.Append(o); if (id & 2) return;
    for (uint j = 1; j < 3; j++) { if (v[j].p.x > 2) { return; } o.a = v[j].a; s.Append(o); }
}
