// Blended texels and mips, each kind of texture, each way at the edges.
// run cs_6_6
// about 2e-2
// out u0:3072
Texture1D<float4> A : register(t5); Texture1DArray<float4> AA : register(t6); Texture2D<float4> B : register(t7); Texture2DArray<float4> BA : register(t8);
Texture3D<float4> C : register(t9); TextureCube<float4> D : register(t10); TextureCubeArray<float4> DA : register(t11);
SamplerState Wrap : register(s0); SamplerState Point : register(s1); SamplerState Mirror : register(s3); SamplerState Border : register(s4); SamplerState Once : register(s5); SamplerState Static : register(s0, space2);
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(48, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float4 u = asfloat(T.Load4(3072 + i * 12)) * 3 - 1; float l = (i & 7) * 0.5, m = i % 3; float3 d = u.xyz - 0.51;
    float4 a = i & 1 ? A.SampleLevel(Wrap, u.x, l) : AA.SampleLevel(Mirror, float2(u.x, m), l), c = i & 1 ? C.SampleLevel(Wrap, u.xyz, l) : C.SampleLevel(Border, u.xyz, l), e = i & 1 ? D.SampleLevel(Wrap, d, l) : DA.SampleLevel(Mirror, float4(d, i >> 1 & 1), l), b;
    [branch] switch (i % 6) { case 0: b = B.SampleLevel(Wrap, u.xy, l); break; case 1: b = B.SampleLevel(Mirror, u.xy, l, int2(3, -2)); break; case 2: b = B.SampleLevel(Border, u.xy, l); break; case 3: b = B.SampleLevel(Once, u.xy, m + 0.2); break; case 4: b = B.SampleLevel(Static, u.xy, l); break; default: b = BA.SampleLevel(Wrap, float3(u.xy, m), l); }
    O.Store4(i * 64, asuint(a)); O.Store4(i * 64 + 16, asuint(b)); O.Store4(i * 64 + 32, asuint(c)); O.Store4(i * 64 + 48, asuint(e));
}
