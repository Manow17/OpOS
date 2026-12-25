// stage ps
// models 4_0 4_1 5_0 5_1
// Inputs of which only parts are used.
#include "world.hlsl"

uint4 main(Pixel p) : SV_Target { return p.n.w + (uint)p.at.y; }
