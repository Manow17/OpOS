// stage ps
// models 4_1 5_0 5_1
// The number of samples of a target of one, and where it lies.
#include "world.hlsl"

float4 main(Pixel p) : SV_Target {
    return float4(GetRenderTargetSamplePosition(0), GetRenderTargetSampleCount(), 1);
}
