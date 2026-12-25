// Whole numbers of 64 bits: arithmetic, comparisons, shifts.
// run cs_6_0 -O0
// out u0:4096
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
uint64_t edge(uint i) { uint l = T.Load(256 + i % 24 * 4), h = i & 1 ? T.Load(256 + i * 7 % 24 * 4) : i & 2 ? 0 : 0xffffffff; return (uint64_t)h << 32 | l; }
void put(uint at, uint64_t v) { O.Store2(at, uint2((uint)v, (uint)(v >> 32))); }

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint64_t a = edge(i), b = edge(i * 5 + i / 24 * 3), d = b ? b : 9; int64_t c = a, e = b == 0 || b == 0xffffffffffffffffull ? 7 : (int64_t)b;
    uint64_t r[6] = {a + b, a - b, a * b, i & 1 ? a / d : a % d, i & 1 ? c / e : c % e, i & 1 ? min(a, b) : max(a, b)};
    for (uint k = 0; k < 6; k++) put(i * 64 + k * 8, r[k]);
    put(i * 64 + 48, i % 3 == 0 ? a << (b & 63) : i % 3 == 1 ? a >> (b & 63) : (uint64_t)(c >> (b & 63)));
    uint q = (a < b) | (a <= b) << 1 | (a == b) << 2 | (c < (int64_t)b) << 3 | (c >= (int64_t)b) << 4 | (min(c, (int64_t)b) == c) << 5 | (max(c, (int64_t)b) == c) << 6;
    O.Store2(i * 64 + 56, uint2(q, (uint)(a & b) ^ (uint)((a | b) >> 32) ^ (uint)(a ^ b)));
}
