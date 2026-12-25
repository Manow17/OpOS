// stage gs
// models 4_0 4_1 5_0 5_1
// Strips of lines made in loops in loops.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct O { float3 p : P; nointerpolation uint2 k : K; };

[maxvertexcount(12)]
void main(line V v[2], uint id : SV_PrimitiveID, inout LineStream<O> s) {
    for (uint j = 0; j < 3; j++) {
        for (uint k = 0; k <= j + (id & 1); k++) { O o; o.p = lerp(v[0].p, v[1].p, k * 0.25).xyz; o.k = uint2(j, k); s.Append(o); } s.RestartStrip();
    }
}
