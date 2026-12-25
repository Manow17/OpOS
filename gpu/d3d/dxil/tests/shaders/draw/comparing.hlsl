// Texels compared with a number at the mip that follows from the pixels.
// run 6_0
// draw 3 1
// about 2e-2
// out target0:1536
Texture2D<float> F : register(t13); SamplerComparisonState Less : register(s2);
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
float4 vs(uint i : SV_VertexID) : SV_Position { return vs_at(i); }
float4 ps(float4 p : SV_Position) : SV_Target { float2 u = p.xy / 16 + 0.017; uint got; return float4(F.SampleCmp(Less, u, 0.4), F.SampleCmp(Less, u * 0.5, 0.6, int2(3, 1)), F.SampleCmp(Less, u, u.x, int2(0, 0), 0.0, got), F.SampleCmpLevelZero(Less, u, 0.5)); }
