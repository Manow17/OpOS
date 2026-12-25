// Numbers of at least 16 bits: the values are such that 16 bits and 32 agree.
// run cs_6_0 -O0
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = T.Load(1024 + i * 4);
    min16float a = (min16float)((int)(w & 63) - 32) * 0.5, b = (min16float)(w >> 8 & 15); min16int c = (min16int)((int)(w << 12) >> 24), d = (min16int)(i & 7); min16uint e = (min16uint)(w >> 24), f = (min16uint)(i + 1);
    O.Store4(i * 32, asuint(float4(a + b, a * b, min(a, b), floor(a))));
    O.Store4(i * 32 + 16, uint4((int)(c * d), (int)(c >> d) + (int)max(c, d), (uint)(e / f) << 16 | (uint)(e % f), (uint)(e << 3) + (a < b) + ((c < d) << 1) + ((e < f) << 2) + ((int)a << 20) + (uint)(float)(min16float)e));
}
