// Arrays, matrices, whole numbers and halves between the stages, read and
// written by numbers known only at run time; targets by a number too.
// run 6_0 -Od | 6_6
// draw 3 1
// about 1e-4
// out target0:1024 target1:1024 target2:1024 target3:1024
struct V { float4 p : SV_Position; float2 a[4] : A; float3x2 m : M; nointerpolation int2 n[2] : N; nointerpolation uint u : U; min16float2 h : H; };
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
V vs(float4 a : ATTR0, uint4 b : ATTR1, uint i : SV_VertexID) {
    V v; v.p = vs_at(i); a /= 64; for (uint k = 0; k < 4; k++) v.a[k ^ (b.w & 0)] = a.xy * k + a.zw; v.m = float3x2(a.xy, a.yz, a.zw); v.n[0] = (int2)b.xy >> 20; v.n[1] = (int2)b.zw >> 24; v.u = b.x >> 12; v.h = (min16float2)(int2(i, 3 - i)); return v;
}
void ps(V v, out float4 c[4] : SV_Target) {
    uint x = v.p.x, y = v.p.y;
    c[0] = float4(v.a[x & 3], v.m[y % 3]); c[1] = float4(v.n[y & 1], v.u, v.h.x); c[2] = 0; c[3] = v.h.y; c[2 + (y & 1)] = float4(v.a[y & 3], v.m[x % 3][y & 1], 1);
}
