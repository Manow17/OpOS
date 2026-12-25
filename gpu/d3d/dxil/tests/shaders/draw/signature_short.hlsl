// Numbers of 16 bits between the stages and out of the last.
// run 6_2 -enable-16bit-types
// draw 3 1
// about 4e-3
// out target0:1536 target1:1536
struct V { float4 p : SV_Position; float16_t3 a : A; nointerpolation int16_t2 b : B; nointerpolation uint16_t c : C; };
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
V vs(float4 a : ATTR0, uint4 b : ATTR1, uint i : SV_VertexID) { V v; v.p = vs_at(i); v.a = (float16_t3)(a.xyz / 64); v.b = (int16_t2)(b.xy >> 20); v.c = (uint16_t)i; return v; }
void ps(V v, out float16_t4 x : SV_Target0, out float4 y : SV_Target1) { x = float16_t4(v.a, 0.5); y = float4(v.b, v.c, 1); }
