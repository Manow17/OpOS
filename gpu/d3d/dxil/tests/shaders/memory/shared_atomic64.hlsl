// The atomic operations of 64 bits on memory of a group (6.6).
// run cs_6_6
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
groupshared uint64_t all[8]; groupshared int64_t low, high; groupshared uint64_t own[32];
uint2 two(uint64_t v) { return uint2((uint)v, (uint)(v >> 32)); }

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint64_t w = (uint64_t)T.Load(1024 + i * 4) << 32 | T.Load(1280 + i * 4), a, b, c;
    own[i] = w; if (i < 8) all[i] = i == 1 || i == 2 ? ~0ull : 0; if (i == 0) { low = 0; high = 0; }
    GroupMemoryBarrierWithGroupSync();
    InterlockedAdd(all[0], w); InterlockedMin(all[1], w); InterlockedAnd(all[2], w | 0xffffull << i); InterlockedMax(all[3], w); InterlockedOr(all[4], 1ull << (i * 2)); InterlockedXor(all[5], w); InterlockedCompareStore(all[6], 0, 1ull << 40);
    InterlockedMin(low, (int64_t)w); InterlockedMax(high, (int64_t)w);
    InterlockedAdd(own[i], 0xffffffffull, a); InterlockedExchange(own[i], w ^ i, b); InterlockedCompareExchange(own[i], i & 1 ? w ^ i : 0, 99, c);
    GroupMemoryBarrierWithGroupSync();
    O.Store4(i * 32, uint4(two(i < 8 ? all[i] : i & 1 ? low : high), two(a)));
    O.Store4(i * 32 + 16, uint4(two(b ^ c), two(own[i])));
}
