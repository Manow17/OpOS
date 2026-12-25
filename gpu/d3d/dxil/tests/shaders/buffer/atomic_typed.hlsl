// The atomic operations on buffers with a format and on buffers of structs.
// run cs_6_6
// out u0:512 u1 u2 u10
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
struct S { int2 a; uint2 b; };
RWBuffer<uint> U : register(u2); RWBuffer<int> I : register(u10); RWStructuredBuffer<S> W : register(u1);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = T.Load(1024 + i * 4), a, b, d; int c, e = (int)w;
    InterlockedAdd(U[0], w); InterlockedMin(U[1], w); InterlockedMax(U[2], w); InterlockedAnd(U[3], w | 1u << (i & 7)); InterlockedOr(U[4], 1u << i); InterlockedXor(U[5], w);
    InterlockedMin(I[0], e); InterlockedMax(I[1], e); InterlockedAdd(I[2], e); InterlockedExchange(U[32 + i], i, a); InterlockedCompareExchange(U[32 + i], i | 1, 500 + i, b); InterlockedCompareStore(I[32 + i], I[32 + i], -5); InterlockedMax(I[32 + i], (int)i - 9, c);
    InterlockedAdd(W[0].b.x, w); InterlockedMin(W[0].a.y, e); InterlockedXor(W[1].b.y, w); InterlockedCompareExchange(W[32 + i].b.y, W[32 + i].b.y, i, d); InterlockedMax(W[32 + i].a.x, 0);
    O.Store4(i * 16, uint4(a, b, c, d));
}
