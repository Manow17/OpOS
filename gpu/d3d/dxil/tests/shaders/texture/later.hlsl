// Comparisons of models after 6.6: at a level, with a bias, with slopes; and
// votes of a square.
// run cs_6_8
// about 2e-2
// out u0:1024
Texture2D<float4> B : register(t7); SamplerComparisonState Less : register(s2);
RWByteAddressBuffer O : register(u0);

[numthreads(8, 4, 1)]
void main(uint2 p : SV_DispatchThreadID) {
    uint i = p.y * 8 + p.x; float2 u = float2(p.x * 2 + 0.5, p.y + 0.5) / 16; float ref = (i % 7) / 7.0;
    O.Store4(i * 32, asuint(float4(B.SampleCmpLevel(Less, u, ref, 1), B.SampleCmpBias(Less, u, ref, 1), B.SampleCmpGrad(Less, u, ref, float2(0.125, 0), float2(0, 0.0625)), B.SampleCmpLevel(Less, u, ref, 0, int2(1, -1)))));
    O.Store4(i * 32 + 16, uint4(QuadAny(i % 5 == 0), QuadAll(i % 5 != 0), QuadAny(p.x > 5), QuadAll(p.x > 5)));
}
