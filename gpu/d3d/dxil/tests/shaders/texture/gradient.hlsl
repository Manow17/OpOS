// The mip from given steps between pixels: steps along one axis, by powers of
// two, so that every way to compute the mip agrees.
// run cs_6_0
// about 2e-2
// out u0:2048
Texture1D<float4> A : register(t5); Texture1DArray<float4> AA : register(t6); Texture2D<float4> B : register(t7); Texture2DArray<float4> BA : register(t8);
Texture3D<float4> C : register(t9); TextureCube<float4> D : register(t10); TextureCubeArray<float4> DA : register(t11);
SamplerState Wrap : register(s0); SamplerState Point : register(s1); SamplerState Mirror : register(s3); SamplerState Border : register(s4); SamplerState Once : register(s5); SamplerState Static : register(s0, space2);
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float4 u = asfloat(T.Load4(3072 + i * 12)); float s = (1u << (i & 3)) / 16.0, m = i % 3;
    float4 a = i & 1 ? A.SampleGrad(Wrap, u.x, s, 0) : AA.SampleGrad(Mirror, float2(u.x, m), 0, s, 1);
    float4 b = i & 1 ? B.SampleGrad(Wrap, u.xy, float2(s, 0), float2(0, s), int2(1, 0)) : BA.SampleGrad(Wrap, float3(u.xy, m), float2(s, 0), float2(0, s * 0.5));
    float4 c = C.SampleGrad(Wrap, u.xyz, float3(s, 0, 0), float3(0, s, 0)), d = i & 1 ? D.SampleGrad(Wrap, float3(1, u.x * 0.8, u.y * 0.8), float3(0, 0, s * 4), 0) : DA.SampleGrad(Wrap, float4(u.x * 0.8, 1, u.y * 0.8, 1), float3(s * 4, 0, 0), 0);
    O.Store4(i * 64, asuint(a)); O.Store4(i * 64 + 16, asuint(b)); O.Store4(i * 64 + 32, asuint(c)); O.Store4(i * 64 + 48, asuint(d));
}
