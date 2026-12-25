// The answer whether what was read is there: it always is, or is nothing.
// run cs_6_0
// out u0:256
struct In { float4 a; uint4 b; };
ByteAddressBuffer T : register(t0); StructuredBuffer<In> S : register(t1); Buffer<uint> N : register(t3); Texture2D<float4> X : register(t7); ByteAddressBuffer Null : register(t20); SamplerState P : register(s1);
RWByteAddressBuffer O : register(u0); RWTexture2D<uint> U : register(u5);

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint s[8], a = T.Load(1024 + i * 4, s[0]), b = S.Load(i, s[1]).b.x, c = N.Load(i, s[2]); float4 d = X.Load(int3(i, 0, 0), int2(0, 0), s[3]) + X.SampleLevel(P, float2(i, 1) / 8, 0, int2(0, 0), s[4]) + X.GatherGreen(P, float2(i, 2) / 8, int2(0, 0), s[5]); uint e = Null.Load(i * 4, s[6]), f = U.Load(int2(i, 1), s[7]), all = 0;
    for (uint k = 0; k < 8; k++) all |= CheckAccessFullyMapped(s[k]) << k;
    O.Store4(i * 32, uint4(all, a ^ b, c ^ e, f)); O.Store4(i * 32 + 16, asuint(d));
}
