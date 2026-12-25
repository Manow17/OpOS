// A vertex shader that reads buffers, textures and constants, and a loop.
// run 6_0 -Od
// draw 6 2
// out target0:1536 target1:1536 depth:512
struct S { float4 a; uint4 b; };
ByteAddressBuffer T : register(t0); StructuredBuffer<S> R : register(t1); Texture2D<float4> B : register(t7); SamplerState Point : register(s1); cbuffer B0 : register(b0) { float4 f[8]; };
struct V { float4 p : SV_Position; nointerpolation float4 a : A; nointerpolation float4 b : B; };
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
V vs(uint i : SV_VertexID, uint n : SV_InstanceID) {
    V v; v.p = vs_at(i % 3); if (i > 2) v.p.y += 0.75; v.p.z = i / 3 * 0.5 + 0.125; uint s = 0; [loop] for (uint k = 0; k <= i / 3 + n; k++) s += T.Load(1024 + k * 4) >> 20;
    v.a = float4(s, R[i / 3 + n * 2].b.x & 255, B.SampleLevel(Point, float2(i / 3, n) / 4 + 0.03, 1).xy); v.b = f[i / 3 + n]; return v;
}
void ps(V v, out float4 a : SV_Target0, out float4 b : SV_Target1) { a = v.a; b = v.b; }
