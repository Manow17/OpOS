// A pixel shader that runs for each sample.
// run 6_0
// draw 3 1
// samples 4
// about 1e-4
// out u0:6144
RWByteAddressBuffer O : register(u0);
struct V { float4 p : SV_Position; sample float2 a : A; float b : B; };
V vs(float4 a : ATTR0, uint i : SV_VertexID) { V v; v.p = float4(i == 1 ? 0.83 : -0.91, i == 2 ? -0.77 : 0.89, 0.5, 1); v.a = a.xy / 64; v.b = a.z / 64; return v; }
float4 ps(V v, uint s : SV_SampleIndex, uint c : SV_Coverage) : SV_Target { uint2 q = v.p.xy; O.Store4(((q.y * 16 + q.x) * 4 + s) * 16, uint4(asuint(v.a), c << 8 | s, asuint(v.p.x + v.p.y))); return 1; }
