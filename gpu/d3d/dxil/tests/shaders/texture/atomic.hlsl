// The atomic operations on textures.
// run cs_6_0
// out u0:512 u5 u6 u7 u8 u11
RWTexture2D<uint> B : register(u5); RWTexture1D<uint> C : register(u6); RWTexture2DArray<uint> D : register(u7); RWTexture3D<uint> E : register(u8); RWTexture1DArray<uint> F : register(u11);
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = T.Load(1024 + i * 4), a, b, c, d; uint2 p = uint2(i & 7, i >> 3); uint3 q = uint3(i & 3, i >> 2 & 3, i >> 4);
    InterlockedAdd(B[uint2(0, 7)], w); InterlockedMin(B[uint2(1, 7)], w); InterlockedMax(C[2], w); InterlockedXor(F[uint2(3, 1)], w); InterlockedAnd(D[uint3(1, 2, 1)], w | 1u << (i & 7)); InterlockedOr(E[uint3(3, 3, 3)], 1u << i);
    InterlockedAdd(B[p], w, a); InterlockedExchange(D[uint3(p, 0)], w, b); InterlockedCompareExchange(E[q], E[q], i, c); InterlockedCompareExchange(E[q], 0xffffffff, 5, d);
    O.Store4(i * 16, uint4(a, b, c, d));
}
