// The comparisons of floats, a bit each, also with their answers turned round,
// and the questions what a float is.
// run cs_6_0 -O0
// groups 4 1 1
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
float edge(uint i) { i &= 31; i = i < 11 ? i : i < 14 ? i + 12 : i == 22 ? 26 : i; return asfloat(T.Load(i * 4)); }

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float a = edge(i), b = edge(i * 11 + (i >> 5) * 5);
    uint r = (a < b) | (a <= b) << 1 | (a > b) << 2 | (a >= b) << 3 | (a == b) << 4 | (a != b) << 5;
    r |= !(a < b) << 8 | !(a <= b) << 9 | !(a > b) << 10 | !(a >= b) << 11 | !(a == b) << 12 | !(a != b) << 13;
    r |= isnan(a) << 16 | isinf(a) << 17 | isfinite(a) << 18 | (bool)a << 19 | (a > b ? 1 : 0) << 20 | any(float2(a, b)) << 21 | all(float2(a, b)) << 22;
    O.Store2(i * 8, uint2(r, asuint(a < b ? a : b)));
}
