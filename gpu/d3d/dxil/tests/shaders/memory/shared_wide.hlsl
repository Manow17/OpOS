// Memory of a group in 64 bits: whole numbers, doubles, and in structs.
// run cs_6_0 -O0
// groups 2 1 1
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
struct Both { uint a; uint64_t b; double c; };
groupshared uint64_t longs[32]; groupshared Both both[16];

[numthreads(32, 1, 1)]
void main(uint g : SV_GroupID, uint i : SV_GroupIndex, uint d : SV_DispatchThreadID) {
    longs[i] = (uint64_t)T.Load(1024 + d * 4) << 32 | d;
    if (i & 1) { both[i >> 1].a = i; both[i >> 1].b = ~(uint64_t)d; both[i >> 1].c = asdouble(i, 0x3ff00000 + g); }
    GroupMemoryBarrierWithGroupSync();
    uint lo, hi; asuint(both[i >> 1].c, lo, hi); uint64_t x = longs[31 - i] + both[i & 15].b;
    O.Store4(d * 16, uint4((uint)x, (uint)(x >> 32), lo + hi, both[(i + 3) & 15].a));
}
