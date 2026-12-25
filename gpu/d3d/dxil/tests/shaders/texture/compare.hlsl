// Texels compared with a number, and the answers blended.
// run cs_6_5
// about 2e-2
// out u0:512
Texture2D<float> F : register(t13); SamplerComparisonState Less : register(s2);
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float2 u = asfloat(T.Load2(3072 + i * 8)); float x = (i & 15) / 16.0 + 0.03; uint got;
    O.Store4(i * 16, asuint(float4(F.SampleCmpLevelZero(Less, u, x), F.SampleCmpLevelZero(Less, u, x, int2(-3, 2)), F.SampleCmpLevelZero(Less, u * 2 - 0.5, 1 - x, int2(1, 1), got), 1)));
}
