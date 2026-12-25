// stage ps
// models 5_0 5_1
// samples 4
// A depth that only shrinks.
#include "world.hlsl"

float4 main(Pixel p, uint k : SV_SampleIndex, out float z : SV_DepthLessEqual) : SV_Target { z = p.at.z * ((uint)p.at.y * 0.125 + k * 0.03125); return p.at.z; }
