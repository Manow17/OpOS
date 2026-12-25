// Floats too small for a whole mantissa, as inputs and as results.
// run cs_6_0 -O0 | cs_6_2 -denorm preserve | cs_6_2 -denorm ftz
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    const uint tiny[8] = {1, 0x80000001, 0x007fffff, 0x807fffff, 0x00400000, 0x00800000, 0x80800001, 0x00000003};
    float a = asfloat(tiny[i & 7] + (T.Load(256) & 0)), b = asfloat(tiny[i * 3 + (i >> 3) & 7]);
    precise float4 r = float4(a + b, a - b, a * 0.5, a * 8388608.0);
    precise float4 s = float4(mad(a, 1.0, b), a * b, a * 2.0, asfloat(0x00800000 + i) * 0.75);
    O.Store4(i * 64, asuint(r)); O.Store4(i * 64 + 16, asuint(s));
    O.Store4(i * 64 + 32, asuint(float4(min(a, b), max(a, b), abs(a), saturate(a))));
    O.Store4(i * 64 + 48, uint4((a < b) | (a == b) << 1 | (a != 0) << 2 | isfinite(a) << 3 | (a > 0) << 4, asuint(floor(a)), asuint(ceil(a)), asuint(i & 1 ? a : b)));
}
