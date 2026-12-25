// Mips that follow from the differences between threads (6.6).
// run cs_6_6
// about 2e-2
// out u0:1536
Texture2D<float4> B : register(t7); TextureCube<float4> C : register(t10); SamplerState Wrap : register(s0); SamplerState Point : register(s1);
RWByteAddressBuffer O : register(u0);

[numthreads(8, 4, 1)]
void main(uint2 p : SV_DispatchThreadID) {
    uint at = (p.y * 8 + p.x) * 48; float2 u = float2(p.x * 2 + 0.5, p.y + 0.5) / 16;
    O.Store4(at, asuint(B.Sample(Wrap, u))); O.Store4(at + 16, asuint(C.Sample(Wrap, float3(u - 0.5, 1))));
    O.Store4(at + 32, asuint(float4(B.SampleBias(Wrap, u, 1).xy, B.Sample(Point, u, int2(1, 1)).yz)));
}
