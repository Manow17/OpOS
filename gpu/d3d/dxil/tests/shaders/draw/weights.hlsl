// The weights of the three corners with perspective, alone: see `draw/corners` (6.1).
// run 6_1
// draw 3 1
// about 1e-4
// out target0:1536
struct V { float4 p : SV_Position; nointerpolation float3 a : A; };

V vs(float4 a : ATTR0, uint i : SV_VertexID) { V v; float w = 1 + i * 0.75; v.p = float4(i == 1 ? 1 : -1, i == 2 ? -1 : 1, 0.5, 1) * w; v.a = a.xyz / 64; return v; }
float4 ps(V v, float3 l : SV_Barycentrics) : SV_Target0 {
    return float4(l, GetAttributeAtVertex(v.a, 0).x * l.x + GetAttributeAtVertex(v.a, 1).x * l.y + GetAttributeAtVertex(v.a, 2).x * l.z);
}
