// stage gs
// models 4_0 4_1 5_0 5_1
// Vertices copied, sorted and changed before they go on.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };

[maxvertexcount(3)]
void main(triangle V v[3], uint id : SV_PrimitiveID, inout TriangleStream<V> s) {
    V t[3] = { v[0], v[1], v[2] }; if (t[0].p.x > t[1].p.x) { V x = t[0]; t[0] = t[1]; t[1] = x; } t[id % 3].a = 5; t[2].n.x = id;
    for (uint j = 0; j < 3; j++) { V w = t[j]; w.p.w = j; s.Append(w); }
}
