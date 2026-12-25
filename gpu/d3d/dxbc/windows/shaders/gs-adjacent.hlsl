// stage gs
// models 4_0 5_0 5_1
// A triangle with its neighbours; vertices found by numbers known only when it runs.
#include "world.hlsl"
struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct O { precise float4 sum : SUM; uint most : MOST; };
[maxvertexcount(4)]
void main(triangleadj V v[6], inout PointStream<O> s) {
    O o = { (float4)0, 0 };
    for (uint i = 0; i < 6; i += 2) o.sum += v[i].p;
    for (i = 1; i < 6; i += 2) o.most = max(o.most, v[i].n.y);
    s.Append(o);
    o.sum = v[o.most % 6].a;
    s.Append(o);
    switch (v[0].n.x % 3) {
    case 0: o.sum = v[1].p; break;
    case 1: o.sum = -v[3].p; break;
    default: return;
    }
    s.Append(o);
}
