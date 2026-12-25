// A triangle over the whole target, with w that differs between its corners.
// run 6_0
// draw 3 1
// out target0 target1:2048 depth:512
struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 b : B; };

V vs(float4 a : ATTR0, uint4 b : ATTR1, uint i : SV_VertexID) {
    V v; float w = 1 + i;
    v.p = float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.25 * i, 1) * w; v.a = a; v.b = b; return v;
}
struct P { float4 a : SV_Target0; float4 b : SV_Target1; };
P ps(V v) { P p; p.a = v.a; p.b = float4(v.p.xyz, v.b.x & 0xffff); return p; }
