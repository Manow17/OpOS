// Quotients and roots.
// run cs_6_0 -O0
// about 1e-6
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float a = asfloat(T.Load(512 + i * 4)), b = asfloat(T.Load(768 + i * 4));
    O.Store4(i * 16, asuint(float4(a / b, sqrt(abs(a)), rsqrt(abs(a)), rcp(b))));
}
