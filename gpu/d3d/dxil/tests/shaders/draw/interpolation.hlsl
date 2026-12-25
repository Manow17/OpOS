// Every way to interpolate, with w that differs between the corners.
// run 6_0
// draw 3 1
// about 1e-4
// out target0:1024 target1:1024 target2:1024
struct V { float4 p : SV_Position; float4 a : A; centroid float2 b : B; noperspective float3 c : C; sample float2 d : D; noperspective centroid float e : E; noperspective sample float2 f : F; nointerpolation float g : G; };

V vs(float4 a : ATTR0, uint i : SV_VertexID) {
    V v; float w = 1 + i * 0.75; v.p = float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1) * w; a /= 64;
    v.a = a; v.b = a.xy; v.c = a.yzw; v.d = a.zw; v.e = a.x; v.f = a.wx; v.g = a.z; return v;
}
void ps(V v, out float4 x : SV_Target0, out float4 y : SV_Target1, out float4 z : SV_Target2) { x = v.a; y = float4(v.b, v.c.xy); z = float4(v.d + v.f, v.e, v.g + v.c.z); }
