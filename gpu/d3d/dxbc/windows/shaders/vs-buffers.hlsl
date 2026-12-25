// stage vs
// models 5_0 5_1
// Structured and raw buffers in a vertex shader, doubles too.
#include "world.hlsl"

struct Out { float4 p : SV_Position; float4 a : A; uint4 b : B; uint4 c : C; };
Out main(Vertex v, uint i : SV_VertexID) {
    Out r;
    r.p = ts[i].a; r.a = float4(ts[31 - i].c, asfloat(ts[i].b)); r.b = tr.Load4(i * 28);
    double d = v.p.x; d = d * 3 + i;
    asuint(d, r.c.x, r.c.y);
    r.c.zw = uint2(countbits(v.n.x), firstbithigh(v.n.y));
    return r;
}
