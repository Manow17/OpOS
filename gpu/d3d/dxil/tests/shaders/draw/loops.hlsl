// Loops and branches before, around and after textures and differences.
// run 6_0 -Od | 6_6
// draw 3 1
// about 2e-2
// out target0:1536
Texture2D<float4> B : register(t7); Texture2D<float4> Four[4] : register(t16); SamplerState Wrap : register(s0); SamplerState Point : register(s1);
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
float4 vs(uint i : SV_VertexID) : SV_Position { return vs_at(i); }
float4 ps(float4 p : SV_Position) : SV_Target {
    uint2 q = p.xy; float2 u = p.xy / 16; float4 s = 0; uint n = 0;
    [loop] for (uint k = 0; k <= (q.x & 7); k++) { if (k == q.y) break; s += B.SampleLevel(Point, u + k / 16.0, 0); n++; if (s.x > 3) { s.y = 1; break; } }
    s += B.Sample(Wrap, u * 2); float4 x = Four[NonUniformResourceIndex(q.y & 3)].Sample(Point, u);
    [branch] if (q.x > 9) { s.z += ddx(p.x * 3); [loop] do s.w += 0.25; while (s.w < 2); if (q.y == 3) return x; }
    return s + x * n;
}
