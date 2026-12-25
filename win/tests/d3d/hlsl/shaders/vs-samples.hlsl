// stage vs
// models 4_0 4_1 5_0 5_1
// Textures and buffers in a vertex shader.
#include "world.hlsl"

struct Out { float4 p : SV_Position; float4 a : A; float4 b : B; };
float4 look(float2 u) { return t2.SampleLevel(sp, u, 0); }

Out main(Vertex v, uint i : SV_VertexID) {
    Out o; o.p = v.p; o.a = look(float2((i & 15) + 0.5, 0.5) / 16); o.b = tb[i] + t1.Load(int2(i & 15, 0)); if (o.a.x > 0.5) o.b.x = 7; return o;
}
