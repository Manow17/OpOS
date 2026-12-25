// The atomic operations of 64 bits on buffers and a texture (6.6).
// run cs_6_6
// out u0:1024 u1 u9 u20
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
RWByteAddressBuffer W : register(u20); RWStructuredBuffer<uint64_t2> S : register(u1); RWTexture2D<uint64_t> X : register(u9);
uint2 two(uint64_t v) { return uint2((uint)v, (uint)(v >> 32)); }

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint64_t w = (uint64_t)T.Load(1024 + i * 4) << 32 | T.Load(1280 + i * 4), a, b, c, d; int64_t e; uint at = 512 + i * 8; uint2 p = uint2(i & 7, 4 + (i >> 3));
    W.InterlockedAdd64(0, w); W.InterlockedMin64(8, w); W.InterlockedMax64(16, w); W.InterlockedAnd64(24, w | 1ull << i); W.InterlockedOr64(32, w); W.InterlockedXor64(40, w); W.InterlockedMin64(48, (int64_t)w, e); W.InterlockedMax64(56, (int64_t)w, e);
    W.InterlockedAdd64(at, w, a); W.InterlockedExchange64(at, w ^ 9, b); W.InterlockedCompareExchange64(at, i & 1 ? w ^ 9 : 0, i, c);
    InterlockedAdd(S[0].x, w); InterlockedXor(S[0].y, w); InterlockedMax(S[1].x, w); InterlockedAdd(S[16 + i].y, 1, d);
    InterlockedAdd(X[uint2(0, 0)], w); InterlockedMin(X[uint2(1, 0)], w); InterlockedOr(X[uint2(2, 1)], w); InterlockedExchange(X[p], w, d); InterlockedCompareStore(X[p], w, i);
    O.Store4(i * 32, uint4(two(a), two(b))); O.Store4(i * 32 + 16, uint4(two(c), two(d)));
}
