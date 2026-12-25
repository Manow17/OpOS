// stage vs
// models 4_0 4_1 5_0 5_1
// The numbers of the vertex and the instance, and the inputs as they are.
#include "world.hlsl"

struct Out { float4 p : SV_Position; uint4 a : A; float4 b : B; uint4 n : N; };
Out main(Vertex v, uint i : SV_VertexID, uint k : SV_InstanceID) {
    Out r;
    r.p = float4(0, 0, 0, 1);
    r.a = uint4(i, k, i * 2 + k, i ^ 31);
    r.b = v.p; r.n = v.n;
    return r;
}
