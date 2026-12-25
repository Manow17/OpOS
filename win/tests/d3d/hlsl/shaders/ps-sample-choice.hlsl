// stage ps
// models 4_0 4_1 5_0 5_1
// inexact
// A sample whose coordinates come out of branches.
#include "world.hlsl"

float4 main(Pixel p) : SV_Target {
    uint2 k = p.at.xy; float2 u; if (k.x > 3) u = k.yx * 0.125; else { u = k * 0.0625; u.y += 0.5; } float4 r = t2.Sample(sp, u + 0.03125);
    r.x += t2.SampleBias(sp, u * 2 + 0.03125, -1).y; float4 q = t2a.Sample(sl, float3(u, k.y % 3)); return k.y & 1 ? r : q;
}
