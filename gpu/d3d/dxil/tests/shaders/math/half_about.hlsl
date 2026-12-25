// Halves of 16 bits: what is not exact.
// run cs_6_2 -enable-16bit-types
// about 4e-3
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float16_t a = (float16_t)asfloat(T.Load(3072 + i * 4)) + (float16_t)0.125, b = (float16_t)asfloat(T.Load(3328 + i * 4)) + (float16_t)0.25;
    O.Store4(i * 64, asuint(float4(sin(a), cos(a), tan(a), asin(a * (float16_t)0.5))));
    O.Store4(i * 64 + 16, asuint(float4(acos(b * (float16_t)0.5), atan(a), sinh(a), cosh(a))));
    O.Store4(i * 64 + 32, asuint(float4(tanh(a), exp2(a), log2(b), sqrt(a))));
    O.Store4(i * 64 + 48, asuint(float4(rsqrt(b), a / b, frac(a), dot(float16_t4(a, b, a, b), float16_t4(b, b, a, a)) + dot(float16_t2(a, b), float16_t2(b, a)) + dot(float16_t3(a, b, b), float16_t3(b, a, a)))));
}
