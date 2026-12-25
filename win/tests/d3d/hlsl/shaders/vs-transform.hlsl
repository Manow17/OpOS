// stage vs
// models 4_0 4_1 5_0 5_1
// The usual path of a vertex: matrices for the object, the bones and the view.
#include "world.hlsl"

struct Bone { row_major float3x4 m; };
static const Bone bones[2] = { { 1, 0, 0, 1, 0, 1, 0, 2, 0, 0, 1, 3 }, { 0, 1, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0 } };
cbuffer View : register(b0) { row_major float4x4 view; float4x4 proj; };
struct Out { float4 p : SV_Position; float3 at : AT; float3 up : UP; };

Out main(Vertex v, uint i : SV_VertexID) {
    float4 w = float4(0.75, 0.25, 0, 0); float3x4 m = bones[i & 1].m * w.x + bones[1 - (i & 1)].m * w.y; Out o; o.at = mul(m, float4(v.p.xyz, 1));
    o.up = mul((float3x3)m, float3(0, 1, 0)); o.p = mul(mul(float4(o.at, 1), view), proj); return o;
}
