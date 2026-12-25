// stage vs
// models 4_0 4_1 5_0 5_1
// Outputs that are read again, changed in loops, and left at one of several returns.
#include "world.hlsl"

struct Out { float4 p : SV_Position; float4 a : A; uint b : B; };

Out main(Vertex v, uint i : SV_VertexID) {
    Out o = (Out)0; o.p = v.p; if (i < 4) return o;
    [loop] for (uint k = 0; k < (i & 7); k++) { o.a += o.p; o.b = o.b * 2 + k; if (o.b > 50) return o; } o.p.xy = o.a.yx; o.b += 1000; return o;
}
