// To whole numbers in four ways, the fraction, the sign and the size.
// run cs_6_0 -O1
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
float edge(uint i) { i &= 31; i = i < 11 ? i : i < 14 ? i + 12 : i == 22 ? 26 : i; return asfloat(T.Load(i * 4)); }

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float a = i < 32 ? edge(i) : asfloat(T.Load(i * 4 + 512));
    O.Store4(i * 32, asuint(float4(floor(a), ceil(a), trunc(a), round(a))));
    O.Store4(i * 32 + 16, uint4(asuint(frac(a)), sign(a), asuint(abs(a)), asuint(-abs(a))));
}
