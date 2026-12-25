// Triangles cut by distances of the vertex shader, and dropped by others.
// run 6_0
// draw 6 1
// about 1e-4
// out target0 depth:512
struct V { float4 p : SV_Position; float3 c : SV_ClipDistance0; float2 d : SV_ClipDistance1; float2 e : SV_CullDistance; };
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
V vs(uint i : SV_VertexID) {
    V v; uint k = i / 3, c = i % 3; v.p = vs_at(c); v.p.z = 0.25 + 0.5 * k; v.c = float3(v.p.x + 0.53, 1, 0.72 - v.p.x); v.d = float2(v.p.y + 0.61, 1); v.e = float2(k ? -1 : 1, c == 0 ? -1 : 1); return v;
}
float4 ps(V v) : SV_Target { return float4(v.c.xy, v.d.x, v.p.z); }
