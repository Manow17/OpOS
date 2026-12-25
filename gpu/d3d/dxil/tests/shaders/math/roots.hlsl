// Quotients, roots, powers and logarithms where the answer is exact by nature:
// zeros, infinities, NaN and below zero.
// run cs_6_4
// about 1e-5
// out u0:512
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(16, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    const uint edges[16] = {0, 0x80000000, 0x3f800000, 0xbf800000, 0x7f800000, 0xff800000, 0x7fc00000, 0x40800000, 0x7f7fffff, 0x42c80000, 0xc2c80000, 0x3e800000, 0x49800000, 0x00800000, 0x43000000, 0xc3000000};
    float a = asfloat(edges[i]); precise float one = 1 / a, zero = 0 / a, by = a / 0.0 * T.Load(4 * 65);
    O.Store4(i * 32, asuint(float4(one, zero, by, sqrt(a))));
    O.Store4(i * 32 + 16, asuint(float4(rsqrt(a), exp2(a), log2(a), rcp(a))));
}
