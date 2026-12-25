// The four texels about a place, each part of them, moved by numbers known
// when compiled and not.
// run cs_6_0
// out u0:3072
Texture1D<float4> A : register(t5); Texture1DArray<float4> AA : register(t6); Texture2D<float4> B : register(t7); Texture2DArray<float4> BA : register(t8);
Texture3D<float4> C : register(t9); TextureCube<float4> D : register(t10); TextureCubeArray<float4> DA : register(t11);
SamplerState Wrap : register(s0); SamplerState Point : register(s1); SamplerState Mirror : register(s3); SamplerState Border : register(s4); SamplerState Once : register(s5); SamplerState Static : register(s0, space2);
Texture2D<uint> N : register(t14); Texture2D<float> F : register(t13);
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(48, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    float2 u = float2(T.Load2(1024 + i * 8) & 31) / 16 - 0.49; int2 o = int2(i & 7, i >> 3) - 4; uint got; float3 d = float3(1, u * 0.5);
    float4 a, b, c;
    [branch] switch (i & 3) { case 0: a = B.Gather(Wrap, u); break; case 1: a = B.GatherGreen(Point, u, int2(3, -2)); break; case 2: a = B.GatherBlue(Wrap, u, o); break; default: a = B.GatherAlpha(Mirror, u, int2(0, 0), int2(1, 2), int2(-3, 4), int2(7, -8)); }
    [branch] switch (i & 3) { case 0: b = BA.GatherRed(Wrap, float3(u, i % 3), o); break; case 1: b = BA.GatherGreen(Point, float3(u, 1)); break; case 2: b = D.GatherBlue(Point, d); break; default: b = DA.GatherAlpha(Point, float4(-d.yxz, 1)); }
    c = i & 1 ? F.Gather(Border, u) : B.GatherRed(Wrap, u, o, o.yx, -o, int2(1, 1), got);
    O.Store4(i * 64, asuint(a)); O.Store4(i * 64 + 16, asuint(b)); O.Store4(i * 64 + 32, asuint(c)); O.Store4(i * 64 + 48, N.Gather(Point, u, o));
}
