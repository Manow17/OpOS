// Pixels that only help their neighbours: at the edges, and after giving up.
// run 6_6
// draw 3 1
// out target0 u0:1024
RWByteAddressBuffer O : register(u0);
float4 vs(uint i : SV_VertexID) : SV_Position { return float4(i == 1 ? 0.83 : -0.91, i == 2 ? -0.77 : 0.89, 0.5, 1); }
float4 ps(float4 p : SV_Position) : SV_Target {
    uint2 q = p.xy; float h = IsHelperLane(), x = ddx_fine(h), y = ddy_fine(h); if (q.x % 3 == 1) discard; float g = IsHelperLane();
    O.InterlockedAdd((q.y * 16 + q.x) * 4, 1); return float4(x, y, ddx_fine(g), h);
}
