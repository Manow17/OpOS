// Textures whose mip follows from the pixels beside, but none before a least
// one, and the answer whether all was there.
// run 6_0
// draw 3 1
// about 2e-2
// out target0:1024 target1:1024
Texture2D<float4> B : register(t7); SamplerState Wrap : register(s0); SamplerState Mirror : register(s3); SamplerState Once : register(s5);
float4 vs(uint i : SV_VertexID) : SV_Position { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
void ps(float4 p : SV_Position, out float4 a : SV_Target0, out float4 b : SV_Target1) {
    float2 u = p.xy / 16 + 0.013; uint got, more;
    a = B.Sample(Mirror, u * 4, int2(2, -1), 1.5) + B.SampleBias(Wrap, u, 0.5, int2(1, 1), 1.0, got); b = B.Sample(Once, u * 0.7, int2(0, 0), 0.0, more) + CheckAccessFullyMapped(got);
}
