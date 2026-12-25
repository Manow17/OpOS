// What a vertex and an instance know of themselves; the last instance is seen.
// run 6_0 -O0
// draw 6 2
// out target0:1536 target1:1536
struct V { float4 p : SV_Position; nointerpolation uint4 a : A; nointerpolation float4 b : B; };
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
V vs(uint i : SV_VertexID, uint n : SV_InstanceID, float4 x : INST0, uint4 y : ATTR1) {
    V v; v.p = vs_at(i % 3); if (i > 2) v.p.x = v.p.x * 0.5 - 0.5; v.a = uint4(i, n, y.x & 0xffff, y.w >> 16); v.b = x; return v;
}
void ps(V v, uint k : SV_PrimitiveID, out float4 a : SV_Target0, out float4 b : SV_Target1) { a = float4(v.a.xyz, k); b = v.b + v.a.w; }
