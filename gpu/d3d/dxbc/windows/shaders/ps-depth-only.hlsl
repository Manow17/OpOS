// stage ps
// models 4_0 5_0 5_1
// samples 4
// A depth and no target, from each sample.
#include "world.hlsl"

void main(Pixel p, out float z : SV_Depth) { z = f[(uint)p.at.x].x * 0.0625 + 0.5; }
