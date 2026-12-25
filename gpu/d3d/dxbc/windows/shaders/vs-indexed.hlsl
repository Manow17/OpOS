// stage vs
// models 4_0 4_1 5_0 5_1
// Outputs written by index in a loop.
#include "world.hlsl"

void main(Vertex v, uint i : SV_VertexID, out float4 p : SV_Position, out float4 a[6] : A) {
    p = v.p;
    for (uint k = 0; k < 6; k++) a[k] = f[(k + i) & 15] * (k + 1);
    a[i % 6].y = 100;
    a[v.n.x % 6] = v.p.wzyx;
}
