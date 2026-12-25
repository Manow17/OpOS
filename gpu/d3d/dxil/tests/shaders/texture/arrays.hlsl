// Textures and samplers in arrays, by one number, by a number a thread, and an
// array without end.
// run cs_6_0 -O0 | cs_6_6
// out u0:1024
Texture2D<float4> Four[4] : register(t16); Texture2D<float4> Many[] : register(t0, space1); SamplerState Any[2] : register(s0);
cbuffer B1 : register(b1) { uint4 c0; };
RWByteAddressBuffer O : register(u0);

[numthreads(16, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float2 u = (float2(i & 3, i >> 2) + 0.5) / 4;
    O.Store4(i * 64, asuint(Four[c0.y].Load(int3(i & 3, i >> 2, 0)))); O.Store4(i * 64 + 16, asuint(Four[NonUniformResourceIndex(i * 7 & 3)].Load(int3(i >> 2, i & 3, 0))));
    O.Store4(i * 64 + 32, asuint(Many[NonUniformResourceIndex((i + 1) & 3)].SampleLevel(Any[c0.x], u, 0)));
    [loop] for (uint k = 0; k < 4; k++) if (k == (i >> 1 & 3)) O.Store4(i * 64 + 48, asuint(Many[NonUniformResourceIndex(k)][uint2(i & 3, 3)]));
}
