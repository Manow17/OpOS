// stage gs
// models 5_0 5_1
// Four instances for each line with its neighbours, strips of lines.
#include "world.hlsl"
struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct O { float4 a : A; uint2 i : I; };
[instance(4)]
[maxvertexcount(5)]
void main(lineadj V v[4], uint i : SV_GSInstanceID, uint id : SV_PrimitiveID, inout LineStream<O> s) {
    O o;
    for (uint k = 0; k <= i; k++) {
        o.a = lerp(v[k].p, v[3 - k].a, 0.25 * i);
        o.i = uint2(id, i * 16 + k);
        s.Append(o);
    }
    if (v[n[1][i]].n.x & 1) {
        o.a = v[n[1][i]].p;
        s.Append(o);
    }
}
