// Whether a pixel is covered in full: only with conservative rasterization.
// run 6_0
// only
// draw 3 1
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
float4 vs(uint i : SV_VertexID) : SV_Position { return vs_at(i); }
float4 ps(float4 p : SV_Position, uint c : SV_InnerCoverage) : SV_Target { return float4(p.xy, c, 1); }
