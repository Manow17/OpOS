// Resources and samplers straight out of the heaps (6.6).
// run cs_6_6 -O0
// out u0:1024 u2
struct Rows { float4 f[8]; };

[numthreads(16, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    RWByteAddressBuffer O = ResourceDescriptorHeap[31]; ByteAddressBuffer T = ResourceDescriptorHeap[1]; ConstantBuffer<Rows> B = ResourceDescriptorHeap[0]; RWBuffer<uint> U = ResourceDescriptorHeap[33];
    Texture2D<float4> X = ResourceDescriptorHeap[NonUniformResourceIndex(17 + (i & 3))]; SamplerState P = SamplerDescriptorHeap[1];
    float2 u = (float2(i & 3, i >> 2) + 0.5) / 4; U[i] = i * 11;
    O.Store4(i * 64, asuint(X.Load(int3(i >> 2, 1, 0)))); O.Store4(i * 64 + 16, asuint(X.SampleLevel(P, u, 0))); O.Store4(i * 64 + 32, asuint(B.f[i & 7])); O.Store4(i * 64 + 48, T.Load4(1024 + i * 16));
}
