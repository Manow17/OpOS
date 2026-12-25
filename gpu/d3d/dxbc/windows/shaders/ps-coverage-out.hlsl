// stage ps
// models 4_1 5_0 5_1
// samples 4
// Choosing the samples to write.
#include "world.hlsl"

float4 main(Pixel p, out uint mask : SV_Coverage) : SV_Target {
    mask = ((uint)p.at.x * 3 + (uint)p.at.y) | 16;
    return f[(uint)p.at.x];
}
