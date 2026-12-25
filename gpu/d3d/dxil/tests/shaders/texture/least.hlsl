// Mips from given steps, but none before a least one.
// run cs_6_0
// about 2e-2
// out u0:1024
Texture1DArray<float4> AA : register(t6); Texture2D<float4> B : register(t7);
SamplerState Wrap : register(s0); SamplerState Mirror : register(s3);
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float2 u = asfloat(T.Load2(3072 + i * 12)); float s = (1u << (i & 3)) / 16.0; uint got;
    O.Store4(i * 32, asuint(AA.SampleGrad(Mirror, float2(u.x, i % 3), 0, s, 1, 0.5)));
    O.Store4(i * 32 + 16, asuint(B.SampleGrad(Wrap, u, float2(s, 0), float2(0, s), int2(1, 0), 1.5, got)));
}
