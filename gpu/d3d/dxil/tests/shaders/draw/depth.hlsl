// A depth of the pixel shader's own, some of it outside 0 to 1.
// run 6_0
// draw 3 1
// out target0:1536 depth:512
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
float4 vs(uint i : SV_VertexID) : SV_Position { return vs_at(i); }
void ps(float4 p : SV_Position, out float4 c : SV_Target, out float z : SV_Depth) { z = p.x / 8 - 0.5; if (p.y > 8) z = p.y / 32; c = float4(p.xyz, z); }
