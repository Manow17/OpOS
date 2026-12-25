// A texture with four samples a texel: each of them, where they lie, and how many
// there are.
// run cs_6_1
// out u0:2064
Texture2DMS<float4> M : register(t12); Texture2DMS<float4, 4> M4 : register(t12);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint got; uint3 size; M.GetDimensions(size.x, size.y, size.z); if (i == 0) O.Store3(2048, size); float2 at = M.GetSamplePosition(i & 3);
    O.Store4(i * 32, asuint(M.Load(int2(i & 7, i >> 3), i & 3))); O.Store4(i * 32 + 16, uint4(asuint(at), asuint(M.sample[3][uint2(i >> 3, i & 7)].x), asuint(M.Load(int2(i & 7, 3), 1, int2(0, 2), got).y)));
}
