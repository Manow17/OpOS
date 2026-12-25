// A resource chosen by a condition, and one that goes into a function.
// run cs_6_6
// out u0:512
Texture2D<float4> Four[4] : register(t16);
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
float4 fetch(Texture2D<float4> t, uint i) { return t.Load(int3(i & 3, i >> 2, 0)); }

[numthreads(16, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = T.Load(1024 + i * 4), n = w & 1 ? 2 : 1; Texture2D<float4> x = Four[NonUniformResourceIndex(n)]; [branch] if (w & 2) n = 3; Texture2D<float4> y = Four[NonUniformResourceIndex(n)];
    O.Store4(i * 32, asuint(fetch(x, i))); O.Store4(i * 32 + 16, asuint(fetch(y, 15 - i)));
}
