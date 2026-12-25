// stage vs
// models 4_0 4_1 5_0 5_1
// Many small outputs that share registers.
#include "world.hlsl"

struct Out {
    float4 p : SV_Position; float a : A; float2 b : B; nointerpolation uint c : C; float3 d : D; nointerpolation int2 e : E;
    noperspective float h : H; centroid float2 j : J; float k[3] : K; };
Out main(Vertex v, uint i : SV_VertexID) {
    Out r;
    r.p = v.p; r.a = v.p.x + 1; r.b = v.p.wz; r.c = v.n.x; r.d = v.p.yyx * 2; r.e = -(int2)v.n.yz;
    r.h = i; r.j = float2(i & 3, i >> 2); r.k[0] = f[i & 15].x; r.k[1] = f[i >> 1].y; r.k[2] = 5;
    return r;
}
