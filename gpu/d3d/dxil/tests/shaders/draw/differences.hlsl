// Differences between the pixels of a square, of all kinds.
// run 6_0
// draw 3 1
// out target0:1536 target1:1536 target2:1536
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
float4 vs(uint i : SV_VertexID) : SV_Position { return vs_at(i); }
void ps(float4 p : SV_Position, out float4 a : SV_Target0, out float4 b : SV_Target1, out float4 c : SV_Target2) {
    float2 q = floor(p.xy); float f = q.x * q.x + q.y * q.y * 17 + q.x * q.y * 3;
    a = float4(ddx_fine(f), ddy_fine(f), ddx_coarse(f), ddy_coarse(f)); b = float4(ddx(q), ddy(q)); float g = 0; [branch] if (q.y > 4) g = f; c = float4(fwidth(q.x * 2), ddx_fine(g), ddy_fine(g), 1);
}
