// stage vs
// models 4_0 4_1 5_0 5_1
// main gives only the position.
#include "world.hlsl"

float4 main(float4 p : P) : SV_Position { return p.yxwz * 2 + 1; }
