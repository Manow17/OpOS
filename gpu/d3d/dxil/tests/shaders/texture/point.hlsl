// The nearest texel, of each kind of texture and of chosen mips: exact.
// run cs_6_0
// out u0:3072
Texture1D<float4> A : register(t5); Texture1DArray<float4> AA : register(t6); Texture2D<float4> B : register(t7); Texture2DArray<float4> BA : register(t8);
Texture3D<float4> C : register(t9); TextureCube<float4> D : register(t10); TextureCubeArray<float4> DA : register(t11);
SamplerState Point : register(s1);
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(48, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float4 u = (T.Load4(1024 + i * 16) % 60 * 4 + 1) / 128.0 - 0.45; float l = i & 3; float3 d = float3(T.Load3(2048 + i * 12) % 97) / 48.0 - 1.003;
    float4 a = i & 1 ? A.SampleLevel(Point, u.x, l) : AA.SampleLevel(Point, float2(u.x, i % 5), l, 2), b = i & 1 ? B.SampleLevel(Point, u.xy, l, int2(-1, 3)) : BA.SampleLevel(Point, float3(u.xy, i % 7 * 0.5), l);
    float4 c = i & 1 ? C.SampleLevel(Point, u.xyz, l) : C.SampleLevel(Point, u.xyz, 0, int3(1, -2, 0)), e = i & 1 ? D.SampleLevel(Point, d, l) : DA.SampleLevel(Point, float4(d, i >> 1 & 1), l);
    O.Store4(i * 64, asuint(a)); O.Store4(i * 64 + 16, asuint(b)); O.Store4(i * 64 + 32, asuint(c)); O.Store4(i * 64 + 48, asuint(e));
}
