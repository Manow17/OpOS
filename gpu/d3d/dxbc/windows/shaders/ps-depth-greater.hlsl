// stage ps
// models 5_0 5_1
// samples 4
// A depth that only grows.
#include "world.hlsl"

float4 main(Pixel p, uint k : SV_SampleIndex, out float z : SV_DepthGreaterEqual) : SV_Target { z = p.at.z + (uint)p.at.x * 0.0625 + k * 0.015625; return p.at.z; }
