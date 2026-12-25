// The atomic operations on memory of a group: all threads on one word, whose
// last value is one for any order, and each thread on its own, with what was
// there before.
// run cs_6_0 -O0 | cs_6_6
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
groupshared uint all[16]; groupshared int low, high; groupshared uint own[32]; groupshared int signs[32]; groupshared float real[32];

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = T.Load(1024 + i * 4), was[4], k = i % 10; int before;
    own[i] = w; signs[i] = (int)w; real[i] = i; if (i < 16) all[i] = i == 2 || i == 3 ? 0xffffffff : 0; if (i == 0) { low = 5; high = 5; }
    GroupMemoryBarrierWithGroupSync();
    InterlockedAdd(all[0], w); InterlockedAdd(all[1], 0xffffffff); InterlockedMin(all[2], w); InterlockedAnd(all[3], w | 1u << (i & 7)); InterlockedMax(all[4], w); InterlockedOr(all[5], 1u << i); InterlockedXor(all[6], w);
    InterlockedMin(low, (int)w); InterlockedMax(high, (int)w); InterlockedCompareStore(all[7], 0, 12); InterlockedAdd(all[8 + (i & 7)], i);
    InterlockedAdd(own[i], 3, was[0]); InterlockedExchange(own[i], w ^ i, was[1]); InterlockedCompareExchange(own[i], i & 1 ? w ^ i : 0, 99, was[2]); InterlockedXor(own[i], 5, was[3]);
    InterlockedMin(signs[i], (int)(i << 24), before); float old; InterlockedExchange(real[i], -1.5, old); InterlockedCompareStoreFloatBitwise(real[i], -1.5, i * 0.5);
    GroupMemoryBarrierWithGroupSync();
    O.Store4(i * 32, uint4(i < 16 ? all[i] : i == 16 ? low : high, was[0] ^ was[1], was[2], was[3]));
    O.Store4(i * 32 + 16, uint4(own[i], signs[i], before, asuint(real[i] + old)));
}
