// Texels written, and read back after the others have written theirs.
// run cs_6_0
// out u0:1024 u4 u5 u6 u7 u8 u11
RWTexture2D<float4> A : register(u4); RWTexture2D<uint> B : register(u5); RWTexture1D<uint> C : register(u6); RWTexture2DArray<uint> D : register(u7); RWTexture3D<uint> E : register(u8); RWTexture1DArray<uint> F : register(u11);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint2 p = uint2(i & 7, i >> 3); uint3 q = uint3(i & 3, i >> 2 & 3, i >> 4);
    O.Store4(i * 16, uint4(asuint(A[p].x), B[p] ^ D[uint3(p, i & 1)], E[q], C[i & 7] ^ F[uint2(i & 7, i >> 3 & 1)]));
    AllMemoryBarrierWithGroupSync();
    if (i & 1) A[p] = float4(i, 0.5, -1, 2); if (i % 3 == 0) B[p] = i * i; D[uint3(p, i >> 5)] = i; if (i < 8) C[i] = i + 70; E[q] = ~i; F[uint2(i & 15, i & 1)] = 3 + (i & 7); B[uint2(8 + i, 0)] = 1;
}
