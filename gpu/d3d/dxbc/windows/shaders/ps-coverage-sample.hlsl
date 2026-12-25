// stage ps
// models 5_0 5_1
// samples 4
// The covered samples as one of many runs for a pixel sees them.
#include "world.hlsl"

uint4 main(Pixel p, uint c : SV_Coverage, uint k : SV_SampleIndex) : SV_Target {
    return uint4(c, k, c >> k, (uint)p.at.x);
}
