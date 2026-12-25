// stage vs
// models 4_0 4_1 5_0 5_1
// Structs in structs, arrays and matrices as outputs.
#include "world.hlsl"

struct In { float3 a : A; nointerpolation int b : B; };
struct Part { float x; float2 y[2]; };
struct Out { float4 p : SV_Position; In q; Part s : S; float2x3 m : M; row_major float2x2 r : R; };

Out main(Vertex v, uint i : SV_VertexID) {
    Out o; o.p = v.p; o.q.a = v.p.zyx; o.q.b = -(int)i; o.s.x = i; o.s.y[0] = v.p.xy; o.s.y[1] = f[i & 15].zw; o.m = float2x3(v.p.xyz, 1, 2, i);
    o.r = float2x2(v.p); return o;
}
