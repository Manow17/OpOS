// A pixel shader that writes to buffers and textures, with its tests first.
// run 6_0
// draw 3 1
// out target0:1536 u0:1024 u5 u2
RWByteAddressBuffer O : register(u0); RWTexture2D<uint> X : register(u5); RWBuffer<uint> U : register(u2);
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
float4 vs(uint i : SV_VertexID) : SV_Position { return vs_at(i); }
[earlydepthstencil] float4 ps(float4 p : SV_Position) : SV_Target { uint2 q = p.xy; uint was; O.Store((q.y * 16 + q.x) * 4, q.x * q.y); if (all(q < 8)) X[q] = q.x | q.y << 8; InterlockedAdd(U[q.x], q.y); InterlockedMax(U[16 + q.y], q.x, was); return p; }
