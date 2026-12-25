// stage vs
// models 4_0 4_1 5_0 5_1
// A vertex shader without a result, and parameters that go in and out.
#include "world.hlsl"

void main(inout float4 p : P, inout uint4 q : N, uint i : SV_VertexID, uint k : SV_InstanceID, out float4 at : SV_Position, out float2 u[2] : U) {
    at = p * 2; p.x += i; q.yz ^= k; u[0] = p.yz; u[1] = float2(i, k); if (i & 1) u[1].x = -1;
}
