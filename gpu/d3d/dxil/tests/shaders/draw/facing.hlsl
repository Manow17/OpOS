// Triangles seen from the front and from behind, and their numbers.
// run 6_0
// draw 12 1
// out target0
float4 vs(uint i : SV_VertexID) : SV_Position {
    uint k = i / 3, c = i % 3; if (k & 1) c = 2 - c; float2 at = float2(k & 1, k >> 1) - float2(1, 1); return float4(at + float2(c == 1 ? 0.97 : 0.01, c == 2 ? 0.96 : 0.02), 0, 1);
}
float4 ps(float4 p : SV_Position, bool f : SV_IsFrontFace, uint k : SV_PrimitiveID) : SV_Target { return float4(f ? 1 : -1, k, p.xy); }
