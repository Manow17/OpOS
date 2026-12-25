// stage vs
// models 4_0 4_1 5_0 5_1
// Inputs of which parts are used, and of other types than they have.
#include "world.hlsl"

struct Out { float4 p : SV_Position; float a : A; nointerpolation uint2 b : B; };

Out main(float2 p : P, uint3 q : N, uint i : SV_VertexID) {
    Out o; o.p = float4(p, i, 1); o.a = q.z & 255; o.b = q.yx; return o;
}
