// Powers and logarithms.
// run cs_6_0
// about 1e-5
// out u0:1280
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(40, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float a = asfloat(T.Load(3072 + i * 4)), b = asfloat(T.Load(3328 + i * 4)), c = abs(asfloat(T.Load(512 + i * 4))) + 0.5;
    O.Store4(i * 32, asuint(float4(exp2(a * 16 - 8), exp(a * 8 - 4), log2(c), log(c))));
    O.Store4(i * 32 + 16, asuint(float4(log10(c), pow(a + 0.25, b * 4), pow(c, 2), pow(b, 3.0))));
}
