// The four pixels of a square, which also are threads of one wave.
// run 6_0
// draw 3 1
// out target0:1536 target1:1536
float4 vs_at(uint i) { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0.5, 1); }
float4 vs(uint i : SV_VertexID) : SV_Position { return vs_at(i); }
void ps(float4 p : SV_Position, out float4 a : SV_Target0, out float4 b : SV_Target1) { uint2 q = p.xy; uint n = q.y * 16 + q.x; a = float4(QuadReadLaneAt(n, 0), QuadReadLaneAt(n, 3), QuadReadAcrossX(n), QuadReadAcrossY(n)); b = float4(QuadReadAcrossDiagonal(n), WaveActiveAnyTrue(q.x > 100), WaveActiveAllTrue(q.x < 100), WaveActiveMin(n) <= n); }
