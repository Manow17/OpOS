// A float taken apart and put together.
// run cs_6_0
// about 1e-4
// out u0:1280
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(40, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float a = asfloat(T.Load(512 + i * 4)), b = asfloat(T.Load(768 + i * 4)), whole, e, f = modf(a, whole), m = frexp(a, e);
    O.Store4(i * 32, asuint(float4(whole, f, m, e)));
    O.Store4(i * 32 + 16, asuint(float4(ldexp(b, (int)i - 30), fmod(a, b), fmod(a, -3.5), a % 2)));
}
