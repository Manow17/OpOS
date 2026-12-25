// stage ps
// models 4_0 4_1 5_0 5_1
// inexact
// Textures with derivatives given or taken before a loop, and in a loop that is unrolled.
#include "world.hlsl"

float4 main(Pixel p) : SV_Target {
    uint2 k = p.at.xy; float2 u = (k * 2 + 0.5) / float2(16, 8), dx = ddx(u), dy = ddy(u); float4 r = 0;
    [loop] for (uint j = 0; j < (k.x & 3) + 1; j++) r += t2.SampleGrad(sp, u + j * 0.125, dx, dy);
    [unroll] for (j = 0; j < 2; j++) r += t2.Sample(sl, u + j * 0.25); [branch] if (k.y > 3) r += t2.SampleLevel(sl, u, 1); return r;
}
