// Whole numbers of 16 bits: everything, the edges in pairs.
// run cs_6_2 -enable-16bit-types -O0
// groups 2 1 1
// out u0:4096
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
uint16_t edge(uint i) { return (uint16_t)T.Load(256 + i % 24 * 4); }

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint16_t a = edge(i), b = edge(i * 5 + i / 24 * 3), d = b ? b : (uint16_t)9; int16_t c = (int16_t)a, e = b == 0 || b == 0xffff ? (int16_t)7 : (int16_t)b; uint16_t n = b & (uint16_t)15;
    uint16_t4 r = uint16_t4(a + b, a - b, a * b, a / d), s = uint16_t4(a % d, c / e, c % e, a << n), t = uint16_t4(a >> n, c >> n, min(a, b), max(c, (int16_t)b)), u = uint16_t4(reversebits(a), a & b, a ^ b, max(a, b));
    uint q = (a < b) | (a >= b) << 1 | (c < (int16_t)b) << 2 | (c > (int16_t)b) << 3 | (a == b) << 4 | countbits(a) << 8 | (firstbitlow(a) & 0xff) << 16 | (firstbithigh(a) & 0xff) << 24;
    if (i & 1) { O.Store<uint16_t4>(i * 32, r); O.Store<uint16_t4>(i * 32 + 8, s); } else { O.Store<uint16_t4>(i * 32, t); O.Store<uint16_t4>(i * 32 + 8, u); }
    O.Store4(i * 32 + 16, uint4(q, firstbithigh(c), (int)min(c, (int16_t)b), mad(a, b, d)));
}
