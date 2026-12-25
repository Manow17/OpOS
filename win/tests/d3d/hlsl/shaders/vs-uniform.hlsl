// stage vs
// models 4_0 4_1 5_0 5_1
// Uniform parameters beside a buffer and beside $Globals, which take the first registers.
#define NO_WORLD // whose buffers have the first registers
#include "world.hlsl"

float4 first;

void main(Vertex v, uniform float4 a, uint i : SV_VertexID, uniform row_major float2x4 b, out float4 p : SV_Position, out float4 q : Q) {
    p = v.p + first; q = b[i & 1] + a * i;
}
