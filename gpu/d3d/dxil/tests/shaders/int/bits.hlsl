// Bits: shifts, whose counts are taken by 32, counted, turned round, found.
// run cs_6_3 -Od
// out u0:3072
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
uint edge(uint i) { return T.Load(256 + i % 24 * 4); }

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint a = edge(i), b = edge(i * 5 + i / 24 * 3), at = i * 48;
    O.Store4(at, uint4(a << b, a >> b, (int)a >> b, a & b));
    O.Store4(at + 16, uint4(a | b, a ^ b, ~a, countbits(a)));
    O.Store4(at + 32, uint4(reversebits(a), firstbitlow(a), firstbithigh(a), firstbithigh((int)a)));
}
