// stage ps
// models 4_0 5_0 5_1
// Targets with one left out.
#include "world.hlsl"

void main(Pixel p, out uint4 b : SV_Target1, out float4 d : SV_Target3) { b = (uint)p.at.x; d = p.at.yyxx; }
