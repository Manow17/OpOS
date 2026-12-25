// Sine, cosine and tangent.
// run cs_6_0
// about 1e-4
// out u0:1024
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float a = asfloat(T.Load(512 + i * 4)), b = asfloat(T.Load(3072 + i * 4)), s, c; sincos(a / 8, s, c);
    O.Store4(i * 16, asuint(float4(sin(a), cos(a), tan(b), s + 2 * c)));
}
