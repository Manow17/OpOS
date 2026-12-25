// A depth of the pixel shader's own, promised to be no less than the triangle's.
// run 6_0
// draw 3 1
// out target0:1536 depth:512
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
float4 vs(uint i : SV_VertexID) : SV_Position { return vs_at(i); }
float4 ps(noperspective centroid float4 p : SV_Position, out float z : SV_DepthGreaterEqual) : SV_Target { z = 0.5 + p.x / 64; return float4(p.xy, z, 1); }
