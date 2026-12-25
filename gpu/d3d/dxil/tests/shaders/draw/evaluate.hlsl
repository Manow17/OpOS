// An attribute asked for at other places in the pixel.
// run 6_0
// draw 3 1
// about 1e-4
// out target0:1536 target1:1536 target2:1536
struct V { float4 p : SV_Position; float2 a : A; noperspective float2 b : B; float c[2] : C; };

V vs(float4 a : ATTR0, uint i : SV_VertexID) { V v; float w = 1 + i * 0.75; v.p = float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1) * w; a /= 64; v.a = a.xy; v.b = a.zw; v.c[0] = a.x; v.c[1] = a.w; return v; }
void ps(V v, out float4 x : SV_Target0, out float4 y : SV_Target1, out float4 z : SV_Target2) {
    int2 q = v.p.xy; x = float4(EvaluateAttributeSnapped(v.a, (q & 15) - 8), EvaluateAttributeSnapped(v.b, int2(-8, 7))); y = float4(EvaluateAttributeCentroid(v.a), EvaluateAttributeAtSample(v.b, 0)); z = float4(EvaluateAttributeSnapped(v.c[q.x & 1], int2(3, 3)), EvaluateAttributeCentroid(v.c[1]), v.a);
}
