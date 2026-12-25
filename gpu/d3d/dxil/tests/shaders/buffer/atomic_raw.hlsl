// The atomic operations on a raw buffer: all threads on one word, and each on
// its own with what was there before.
// run cs_6_0 -O0
// out u0:512 u20
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
RWByteAddressBuffer W : register(u20);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = T.Load(1024 + i * 4), a, b, c, d, at = 512 + i * 4; int e; float f;
    W.InterlockedAdd(0, w); W.InterlockedMin(4, w); W.InterlockedMax(8, w); W.InterlockedAnd(12, w | 1u << (i & 7)); W.InterlockedOr(16, 1u << i); W.InterlockedXor(20, w); W.InterlockedMin(24, (int)w, e); W.InterlockedMax(28, (int)w, e);
    W.InterlockedAdd(at, w, a); W.InterlockedExchange(at, w * 3, b); W.InterlockedCompareExchange(at, i & 1 ? w * 3 : 1, i, c); W.InterlockedCompareStore(at, i, 1000 + i); W.InterlockedXor(at, 0xff, d);
    W.InterlockedExchangeFloat(256 + i * 4, i * 0.5, f); W.InterlockedCompareStoreFloatBitwise(256 + i * 4, 2.5, 100);
    O.Store4(i * 16, uint4(a, b ^ asuint(f), c, d));
}
