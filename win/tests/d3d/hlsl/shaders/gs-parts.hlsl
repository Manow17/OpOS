// stage gs
// models 4_0 4_1 5_0 5_1
// Outputs that keep the values of the vertex before where the next leaves them.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct O { float4 p : SV_Position; float2 a : A; float3 b : B; };

[maxvertexcount(4)]
void main(point V v[1], uint id : SV_PrimitiveID, inout PointStream<O> s) {
    O o = (O)0; o.p = v[0].p; s.Append(o); o.a.x = id; s.Append(o); o.b.yz = v[0].a.xy; s.Append(o); o.a = o.b.zy; o.p.x += 1; s.Append(o);
}
