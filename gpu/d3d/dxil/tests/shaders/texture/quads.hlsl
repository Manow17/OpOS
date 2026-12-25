// Differences between neighbours, and the mip they choose, without pixels (6.6).
// run cs_6_6
// about 2e-2
// out u0:1536
Texture2D<float4> B : register(t7); SamplerState Wrap : register(s0); SamplerState Point : register(s1);
RWByteAddressBuffer O : register(u0);

[numthreads(8, 4, 1)]
void main(uint2 p : SV_DispatchThreadID) {
    uint at = (p.y * 8 + p.x) * 48; float f = p.x * p.x + p.y * p.y * 10 + p.x * p.y * 100; float2 u = float2(p.x * 2 + 0.5, p.y + 0.5) / 16;
    O.Store4(at, asuint(float4(ddx_fine(f), ddy_fine(f), ddx_coarse(f), ddy_coarse(f))));
    O.Store4(at + 16, asuint(B.Sample(Wrap, u))); O.Store4(at + 32, asuint(float4(B.CalculateLevelOfDetail(Wrap, u), B.CalculateLevelOfDetailUnclamped(Wrap, u * 64), B.SampleBias(Wrap, u, 1).x, B.Sample(Point, u, int2(1, 1)).y)));
}
