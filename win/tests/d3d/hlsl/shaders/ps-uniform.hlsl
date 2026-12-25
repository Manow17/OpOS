// stage ps
// models 4_0 4_1 5_0 5_1
// Parameters of main that are uniform lie in a buffer of their own.
#define NO_WORLD // whose buffers have the first registers
#include "world.hlsl"

float4 main(Pixel p, uniform float4 a, uniform float2x2 b, uniform float c[2]) : SV_Target {
    uint2 k = p.at.xy; return a * k.x + float4((float2)b[1], c[1], c[k.y & 1]);
}
