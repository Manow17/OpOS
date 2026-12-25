// stage gs
// models 5_0 5_1
// Several instances, each with a part of the work. No early return: on WARP it ends the later instances too.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct O { float4 p : SV_Position; nointerpolation uint3 id : ID; };
static const float4 turn[4] = { 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1 };

[instance(4)]
[maxvertexcount(2)]
void main(line V v[2], uint k : SV_GSInstanceID, uint id : SV_PrimitiveID, inout LineStream<O> s) {
    if (k != (id & 3)) for (uint j = 0; j < 2; j++) { O o; o.p = v[j ^ (k & 1)].p + turn[k]; o.id = uint3(k, id, j); s.Append(o); }
}
