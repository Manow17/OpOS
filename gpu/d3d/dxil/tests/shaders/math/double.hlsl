// Doubles: arithmetic and comparisons that are exact or rounded once.
// One thread a group: with more, WARP gives some conversions of doubles the
// sign of a neighbour.
// run cs_6_0 -O0
// groups 32 1 1
// out u0:2560
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(1, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    double a = asdouble(T.Load(1024 + i * 4), i < 24 ? 0x3ff00000 + (T.Load(1536 + i * 4) >> 8) : 0xc0000000 + (i - 24) * 0x100001), b = (double)asfloat(T.Load(512 + i * 4)) * 1.1L;
    if (i == 5) b = a; if (i == 6) b = 0; if (i == 7) b = asdouble(0, 0x7ff00000); if (i == 8) b = asdouble(0, 0x7ff80000);
    precise double r[5] = {a + b, a * b, min(a, b), max(a, -b), a - b}; precise double s = fma(a, b, a);
    uint at = i * 80, lo, hi;
    for (uint k = 0; k < 5; k++) { asuint(r[k], lo, hi); O.Store2(at + k * 8, uint2(lo, hi)); }
    asuint(s, lo, hi); O.Store2(at + 40, uint2(lo, hi)); asuint(abs(b), lo, hi); O.Store2(at + 48, uint2(lo, hi)); asuint(saturate(a - 1), lo, hi); O.Store2(at + 56, uint2(lo, hi));
    O.Store4(at + 64, uint4((a < b) | (a <= b) << 1 | (a == b) << 2 | (a != b) << 3 | (a > b) << 4 | (a >= b) << 5, asuint((float)(a + b)), (int)b, (uint)abs(b)));
}
