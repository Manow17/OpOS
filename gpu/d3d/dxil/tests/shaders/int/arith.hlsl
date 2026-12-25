// Whole numbers: sums, products, the edges in pairs; quotients where defined.
// run cs_6_0 -O0
// groups 2 1 1
// out u0:4096
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
uint edge(uint i) { return T.Load(256 + i % 24 * 4); }

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint a = edge(i), b = edge(i * 5 + i / 24 * 3), d = b ? b : 9; int e = b == 0 || b == 0xffffffff ? 7 : (int)b;
    O.Store4(i * 32, uint4(a + b, a - b, a * b, -(int)a));
    O.Store4(i * 32 + 16, uint4(a / d, a % d, (int)a / e, (int)a % e));
}
