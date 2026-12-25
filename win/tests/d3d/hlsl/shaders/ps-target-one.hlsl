// stage ps
// models 4_0 4_1 5_0 5_1
// main gives a single number; the other parts are not written.
#include "world.hlsl"

float main(Pixel p) : SV_Target { return floor(p.at.x) * 0.5 + 1; }
