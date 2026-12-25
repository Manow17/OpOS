// Whole numbers compared, the lesser and the greater, with a sign and without.
// run cs_6_5 -O1
// groups 2 1 1
// out u0:4096
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
uint edge(uint i) { return T.Load(256 + i % 24 * 4); }

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint a = edge(i), b = edge(i * 5 + i / 24 * 3); int c = a, d = b;
    uint r = (a < b) | (a <= b) << 1 | (a > b) << 2 | (a >= b) << 3 | (a == b) << 4 | (a != b) << 5 | (c < d) << 6 | (c <= d) << 7 | (c > d) << 8 | (c >= d) << 9;
    O.Store4(i * 32, uint4(r, min(a, b), max(a, b), min(c, d)));
    O.Store4(i * 32 + 16, uint4(max(c, d), abs(c), sign(c), clamp(c, -5, d)));
}
