// stage ps
// models 4_1 5_0 5_1
// samples 4
// The number of samples of the target and where they lie.
#include "world.hlsl"

float4 main(Pixel p) : SV_Target {
    uint k = (uint)p.at.x & 3;
    return float4(GetRenderTargetSamplePosition(k), GetRenderTargetSampleCount(), k);
}
