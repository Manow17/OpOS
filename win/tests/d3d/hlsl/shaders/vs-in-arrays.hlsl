// stage vs
// models 4_0 4_1 5_0 5_1
// Inputs copied to an array that is read with a variable index.
#include "world.hlsl"

struct Out { float4 p : SV_Position; float4 a : A; float b : B; };

Out main(Vertex v, uint i : SV_VertexID) {
    float4 t[3]; t[0] = v.p; t[1] = v.p.wzyx * 2; t[2] = (v.n & 255); Out o; o.p = t[i % 3]; o.a = t[(i + 1) % 3]; o.b = t[(i + 2) % 3][1]; return o;
}
