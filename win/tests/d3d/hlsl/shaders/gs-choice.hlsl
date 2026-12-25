// stage gs
// models 4_0 4_1 5_0 5_1
// The number of vertices hangs on the input, with outputs built once.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct O { float4 p : SV_Position; float4 c : C; };

[maxvertexcount(6)]
void main(triangle V v[3], uint id : SV_PrimitiveID, inout TriangleStream<O> s) {
    O o[3] = { (O)0, (O)0, (O)0 }; for (uint j = 0; j < 3; j++) { o[j].p = v[j].p; o[j].c = v[(j + 1) % 3].a; } s.Append(o[0]); s.Append(o[1]);
    s.Append(o[2]); if (id % 3 == 0) return; s.RestartStrip(); for (int k = 2; k >= 0; k--) { o[k].p.x += id; s.Append(o[k]); }
}
