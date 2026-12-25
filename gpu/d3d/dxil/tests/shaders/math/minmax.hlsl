// The lesser, the greater, between 0 and 1, between two: edges in pairs.
// run cs_6_1 -O0
// groups 2 1 1
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
float edge(uint i) { i &= 31; i = i < 11 ? i : i < 14 ? i + 12 : i == 22 ? 26 : i; return asfloat(T.Load(i * 4)); }

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float a = edge(i), b = edge(i * 11 + (i >> 5) * 5);
    O.Store4(i * 16, asuint(float4(min(a, b), max(a, b), saturate(a), clamp(b, -2, a))));
}
