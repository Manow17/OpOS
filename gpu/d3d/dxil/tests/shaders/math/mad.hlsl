// A product and a sum in one: whole numbers, where one rounding and two agree,
// and the edges, where a precise one shows which it is.
// run cs_6_5
// groups 2 1 1
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
float edge(uint i) { i &= 31; i = i < 11 ? i : i < 14 ? i + 12 : i == 22 ? 26 : i; return asfloat(T.Load(i * 4)); }

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float a = edge(i), b = edge(i * 11 + (i >> 5) * 5), c = edge(i * 7 + 3);
    int3 n = (int3)T.Load3(1024 + i * 12) >> 20;
    float3 m = asfloat(T.Load3(512 + (i & 31) * 12));
    precise float r = mad(a, b, c), s = mad(m.x, m.y, m.z);
    O.Store4(i * 16, uint4(asuint(r), asuint(s), asuint(mad((float)n.x, (float)n.y, (float)n.z)), mad(n.x, n.y, n.z)));
}
