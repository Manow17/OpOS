// The number of the view, 0 where there is only one (6.1).
// run 6_1
// draw 3 1
// out target0:1536
struct V { float4 p : SV_Position; nointerpolation uint n : N; };
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
V vs(uint i : SV_VertexID, uint n : SV_ViewID) { V v; v.p = vs_at(i); v.n = n + 5; return v; }
float4 ps(V v, uint n : SV_ViewID) : SV_Target { return float4(v.n, n, 0, 1); }
