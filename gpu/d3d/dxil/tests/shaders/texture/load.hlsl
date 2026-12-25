// Texels read by their numbers, from each mip, and outside the texture.
// run cs_6_0 -O0
// out u0:1024
Texture2D<float4> T7 : register(t7);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    int3 p = int3(i * 5 & 15, i >> 2, i & 3);
    O.Store4(i * 16, asuint(T7.Load(p) + T7.Load(int3(i & 7, i >> 3, 0), int2(-1, 1))));
}
