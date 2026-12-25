// Bits of whole numbers of 64: counted, turned round, found.
// run cs_6_0
// out u0:1536
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(48, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint64_t a = (uint64_t)T.Load(256 + i * 7 % 24 * 4) << 32 | T.Load(256 + i % 24 * 4); if (i >= 40) a = 1ull << (i * 9 % 64); if (i == 47) a = 0;
    uint64_t t = reversebits(a);
    O.Store4(i * 32, uint4((uint)t, (uint)(t >> 32), countbits(a), firstbitlow(a)));
    O.Store4(i * 32 + 16, uint4(firstbithigh(a), firstbithigh((int64_t)a), (uint)abs((int64_t)a), (uint)(a >> 33)));
}
