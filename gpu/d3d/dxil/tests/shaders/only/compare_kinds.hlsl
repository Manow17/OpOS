// Comparisons on the kinds of textures of which the world has none to compare.
// run cs_6_0 -O0
// only
Texture1D<float> A : register(t5); Texture1DArray<float> AA : register(t6); Texture2DArray<float> BA : register(t8); TextureCube<float> D : register(t10); TextureCubeArray<float> DA : register(t11); SamplerComparisonState Less : register(s2);
RWByteAddressBuffer O : register(u0);

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float4 u = i / 8.0; float4 a = float4(A.SampleCmpLevelZero(Less, u.x, 0.5), AA.SampleCmpLevelZero(Less, u.xy, 0.5, 1), BA.SampleCmpLevelZero(Less, u.xyz, 0.5, int2(1, 2)), D.SampleCmpLevelZero(Less, u.xyz, 0.5));
    a += BA.GatherCmp(Less, u.xyz, 0.5, int2(1, 1)) + D.GatherCmp(Less, u.xyz, 0.5) + DA.GatherCmp(Less, u, 0.5) + DA.SampleCmpLevelZero(Less, u, 0.5); O.Store4(i * 16, asuint(a));
}
