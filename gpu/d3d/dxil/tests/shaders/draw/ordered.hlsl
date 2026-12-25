// Writes in the order of the triangles: three instances, one over the other.
// run 6_6
// draw 3 3
// out target0:1536 u0:1024 u5 u2
RasterizerOrderedByteAddressBuffer O : register(u0); RasterizerOrderedTexture2D<uint> X : register(u5); RasterizerOrderedBuffer<uint> U : register(u2);
struct V { float4 p : SV_Position; nointerpolation uint n : N; };
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
V vs(uint i : SV_VertexID, uint n : SV_InstanceID) { V v; v.p = vs_at(i); v.n = n; return v; }
float4 ps(V v) : SV_Target { uint2 q = v.p.xy; uint at = (q.y * 16 + q.x) * 4, x = O.Load(at) * 10 + v.n + 1; O.Store(at, x); if (all(q < 8)) { X[q] = X[q] * 3 + v.n; U[q.y * 8 + q.x] = U[q.y * 8 + q.x] * 5 + v.n; } return float4(x, v.n, 0, 1); }
