// A pixel shader that sets the stencil's reference, where there is no stencil.
// run 6_0
// draw 3 1
// out target0:1536
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
float4 vs(uint i : SV_VertexID) : SV_Position { return vs_at(i); }
float4 ps(float4 p : SV_Position, out uint s : SV_StencilRef) : SV_Target { s = p.x; return float4(p.xy, s, 1); }
