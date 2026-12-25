// Halves of 16 bits: arithmetic, comparisons, whole numbers.
// run cs_6_2 -enable-16bit-types
// groups 2 1 1
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
float16_t edge(uint i) {
    const uint16_t e[16] = {0, 0x8000, 0x3c00, 0xbc00, 0x3800, 0xb800, 0x3e00, 0x4100, 0xc100, 0x7bff, 0xfbff, 0x7c00, 0xfc00, 0x7e00, 0x3bff, 0x5555};
    return asfloat16(e[i & 15]);
}

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float16_t a = edge(i), b = edge(i * 7 + (i >> 4) * 3), c = asfloat16((uint16_t)(T.Load(1024 + (i >> 1) * 4) >> (i & 1) * 16 & 0x3fff) + (uint16_t)0x1000);
    precise float16_t4 r = float16_t4(a + b, a * c, a - c, mad(a, b, c));
    float16_t4 s = float16_t4(min(a, b), max(a, c), floor(c), round(c * a));
    uint q = (a < b) | (a <= b) << 1 | (a == b) << 2 | (a != b) << 3 | isnan(a) << 4 | isinf(a) << 5 | isfinite(b) << 6;
    O.Store<uint16_t4>(i * 16, asuint16(i & 1 ? s : r));
    O.Store2(i * 16 + 8, uint2(q | (uint)asuint16(saturate(a)) << 16, (uint)asuint16(-a) | (uint)asuint16(abs(b)) << 16));
}
