// stage ps
// models 4_1 5_0 5_1
// samples 4
// Run once for each sample.
#include "world.hlsl"

float4 main(Pixel p, uint s : SV_SampleIndex) : SV_Target {
    uint2 k = p.at.xy; float4 r = f[(k.x + s * 4) & 15]; r.y = s; if (s & 1) r.z = k.y; return r;
}
