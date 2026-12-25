// The four texels about a place compared with a number.
// run cs_6_0
// out u0:1024
Texture2D<float> F : register(t13); SamplerComparisonState Less : register(s2);
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float2 u = float2(T.Load2(1024 + i * 8) & 31) / 16 - 0.49; int2 o = int2(i & 7, i >> 3) - 4; float x = (i & 15) / 16.0 + 0.03; uint got;
    O.Store4(i * 32, asuint(i & 1 ? F.GatherCmp(Less, u, x) : F.GatherCmp(Less, u, x, int2(2, 1))));
    O.Store4(i * 32 + 16, asuint(i & 1 ? F.GatherCmpRed(Less, u, x, o) : F.GatherCmpRed(Less, u, x, o, o.yx, int2(0, 0), -o, got)));
}
