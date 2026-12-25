// Texels by their numbers from every kind of texture, and beyond their ends.
// run cs_6_6
// out u0:2048
Texture1D<float4> A : register(t5); Texture1DArray<float4> AA : register(t6); Texture2D<float4> B : register(t7); Texture2DArray<float4> BA : register(t8);
Texture3D<float4> C : register(t9); TextureCube<float4> D : register(t10); TextureCubeArray<float4> DA : register(t11);
Texture2D<float> R : register(t13); Texture2D<uint> N : register(t14);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float4 a = A.Load(int2(i & 15, i >> 4)) + AA.Load(int3(i * 3 & 15, i % 4, 0)) * 2, b = BA.Load(int4(i & 7, i >> 3, i % 3, i & 1)), c = C.Load(int4(i & 7, i >> 2, i * 5 & 7, i >> 4));
    O.Store4(i * 64, asuint(a)); O.Store4(i * 64 + 16, asuint(b)); O.Store4(i * 64 + 32, asuint(c));
    O.Store4(i * 64 + 48, uint4(asuint(R[uint2(i & 15, i >> 1)]), N[uint2(i >> 1, i)], N.Load(int3(i, 2, 0), int2(-2, 1)), asuint(B.mips[i & 7][uint2(i & 3, 1)].z)));
}
