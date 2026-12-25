// profile vs_4_0 vs_4_1 vs_5_0
// Every row of a vertex shader's inputs has a register of its own.
struct V { float a; float2 b; };

float4 main(uint i : SV_VertexID, float a : A, float b[2] : B, float4x4 m : M, uint k : SV_InstanceID, bool z : Z, row_major float2x3 n : N, V v : V, int2 q : Q) : SV_Position {
    return i + a + b[1] + m[2] + k + z + n._m12 + v.b.y + q.x;
}
