// Textures whose mip follows from the pixels beside: every kind of texture,
// moved, with a bias.
// run 6_0
// draw 3 1
// about 2e-2
// out target0:1024 target1:1024 target2:1024 target3:1024
Texture1D<float4> A : register(t5); Texture1DArray<float4> AA : register(t6); Texture2D<float4> B : register(t7); Texture2DArray<float4> BA : register(t8); Texture3D<float4> C : register(t9); TextureCube<float4> D : register(t10); TextureCubeArray<float4> DA : register(t11);
SamplerState Wrap : register(s0); SamplerState Mirror : register(s3); SamplerState Once : register(s5);
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
float4 vs(uint i : SV_VertexID) : SV_Position { return vs_at(i); }
void ps(float4 p : SV_Position, out float4 a : SV_Target0, out float4 b : SV_Target1, out float4 c : SV_Target2, out float4 d : SV_Target3) {
    float2 u = p.xy / 16 + 0.013; float3 e = float3(1, u - 0.5);
    a = B.Sample(Wrap, u * 2) + B.SampleBias(Wrap, u, 1.25) + B.Sample(Mirror, u * 4, int2(2, -1)) + B.SampleBias(Wrap, u, 0.5, int2(1, 1));
    b = A.Sample(Wrap, u.x * 4) + AA.SampleBias(Wrap, float2(u.x, 1), 2) + BA.Sample(Wrap, float3(u.x * 2, u.y, 2)); c = C.Sample(Wrap, float3(u, 0.3), int3(0, 1, 2)) + D.Sample(Wrap, e) + DA.SampleBias(Wrap, float4(e.yxz, 1), 1);
    d = float4(B.CalculateLevelOfDetail(Wrap, u * 5.5), B.CalculateLevelOfDetailUnclamped(Wrap, u * 0.25), D.CalculateLevelOfDetail(Wrap, e), 1) + B.Sample(Once, u * 0.7);
}
