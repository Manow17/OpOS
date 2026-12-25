// stage vs
// models 4_0 4_1 5_0 5_1
// Inputs read by component, and an array filled from them.
#include "world.hlsl"

struct Out { float4 p : SV_Position; float4 a : A; uint4 b : B; };
Out main(Vertex v, uint i : SV_VertexID) {
    float4 t[3] = { v.p, v.p.wzyx, f[i & 15] };
    Out r;
    r.p = v.p; r.a = t[i % 3] * v.p[i & 3]; r.b = uint4(v.n[i & 3], v.n[3 - (i & 3)], i, 0);
    return r;
}
