// The weights of the three corners, and what each corner has (6.1).
// run 6_1
// draw 3 1
// about 1e-4
// out target0:1536 target1:1536 target2:1536
struct V { float4 p : SV_Position; nointerpolation float3 a : A; nointerpolation uint b : B; };

V vs(float4 a : ATTR0, uint4 b : ATTR1, uint i : SV_VertexID) { V v; float w = 1 + i * 0.75; v.p = float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1) * w; v.a = a.xyz / 64; v.b = b.x >> 16; return v; }
void ps(V v, float3 l : SV_Barycentrics, noperspective float3 n : SV_Barycentrics1, out float4 x : SV_Target0, out float4 y : SV_Target1, out float4 z : SV_Target2) {
    float3 a = GetAttributeAtVertex(v.a, 0), b = GetAttributeAtVertex(v.a, 1), c = GetAttributeAtVertex(v.a, 2);
    x = float4(l, a.x * l.x + b.x * l.y + c.x * l.z); y = float4(n, a.z); z = float4(b.y, c.z, GetAttributeAtVertex(v.b, 2), GetAttributeAtVertex(v.b, 1));
}
