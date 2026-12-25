// stage vs
// models 4_0 4_1 5_0 5_1
// A vertex shader that makes a shape out of its number.
#include "world.hlsl"

struct Out { float4 p : SV_Position; float2 u : U; };

float2 corner(uint k) {
    switch (k) { case 0: return float2(-1, -1); case 1: return float2(1, -1); case 2: return float2(-1, 1); } return 1;
}

Out main(uint i : SV_VertexID, uint k : SV_InstanceID) {
    Out o; float2 c = corner(i % 4); o.p = float4(c * 0.5 + k, 0, 1); o.u = c * float2(0.5, -0.5) + 0.5; if (i >= 4) o.u += (i / 4) * 2; return o;
}
