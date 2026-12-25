// stage vs
// models 4_0 4_1 5_0 5_1
// inexact
// Textures and buffers read from a vertex shader.
#include "world.hlsl"

struct Out { float4 p : SV_Position; float4 a : A; float4 b : B; float4 c : C; uint4 d : D; };
Out main(Vertex v, uint i : SV_VertexID) {
    float2 uv = float2(i * 0.03125, 0.6875);
    Out r;
    r.p = tb[i];
    r.a = t2.Load(int3(i & 15, i >> 2, 0));
    r.b = t2.SampleLevel(sl, uv, i & 3);
    r.c = t2a.SampleLevel(sp, float3(uv + 0.03, i % 3), 1);
    r.d = tu.Load(int3(i & 7, i >> 3, 0)) + tbu[i];
    return r;
}
