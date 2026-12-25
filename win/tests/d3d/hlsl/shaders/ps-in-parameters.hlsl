// stage ps
// models 4_0 4_1 5_0 5_1
// The inputs one by one as parameters, and one that main changes.
#include "world.hlsl"

uint4 main(float4 at : SV_Position, float4 a : A, noperspective float4 b : B, nointerpolation uint4 q : N, centroid float4 c : C, sample float4 d : D) : SV_Target {
    at.xy = floor(at.xy) * 2; q ^= (uint)at.x; at = at.yxzw; return uint4(q.xy, (uint2)at.xy);
}
