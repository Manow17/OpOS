// How large each texture is, at each mip.
// run cs_6_0
// out u0:640
Texture1D<float4> A : register(t5); Texture1DArray<float4> AA : register(t6); Texture2D<float4> B : register(t7); Texture2DArray<float4> BA : register(t8);
Texture3D<float4> C : register(t9); TextureCube<float4> D : register(t10); TextureCubeArray<float4> DA : register(t11);
Texture2D<uint> N : register(t14); Texture2D<float4> None : register(t15);
RWTexture2D<float4> U4 : register(u4); RWTexture1D<uint> U6 : register(u6); RWTexture2DArray<uint> U7 : register(u7); RWTexture3D<uint> U8 : register(u8); RWTexture1DArray<uint> U11 : register(u11);
RWByteAddressBuffer O : register(u0);

[numthreads(4, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint4 r[10]; uint k; r[7] = 0; r[0] = r[1] = r[2] = r[5] = r[9] = 0;
    A.GetDimensions(i, r[0].x, r[0].y); AA.GetDimensions(i, r[1].x, r[1].y, r[1].z); B.GetDimensions(i, r[2].x, r[2].y, r[2].z); BA.GetDimensions(i, r[3].x, r[3].y, r[3].z, r[3].w); C.GetDimensions(i, r[4].x, r[4].y, r[4].z, r[4].w);
    D.GetDimensions(i, r[5].x, r[5].y, r[5].z); DA.GetDimensions(i, r[6].x, r[6].y, r[6].z, r[6].w); None.GetDimensions(r[7].w, k);
    U4.GetDimensions(r[8].x, r[8].y); U6.GetDimensions(r[8].z); U11.GetDimensions(r[8].w, k); r[8].w = r[8].w << 8 | k; U8.GetDimensions(r[9].x, r[9].y, r[9].z); uint2 h; U7.GetDimensions(h.x, h.y, r[9].w);
    [unroll] for (uint n = 0; n < 10; n++) O.Store4((i * 10 + n) * 16, r[n]);
}
