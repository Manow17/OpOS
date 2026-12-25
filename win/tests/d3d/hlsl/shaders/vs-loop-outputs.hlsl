// stage vs
// models 4_0 4_1 5_0 5_1
// Every register written in a loop, with indices that are known.
#include "world.hlsl"

struct Out { float4 p : SV_Position; float3 a[4] : A; nointerpolation int b[2] : B; };

Out main(Vertex v, uint i : SV_VertexID) {
    Out o; o.p = v.p; for (uint k = 0; k < 4; k++) o.a[k] = v.p.xyz * k + i; for (k = 1; k < 4; k++) o.a[k].y += o.a[k - 1].x; o.b[0] = (int)v.n.x;
    o.b[1] = -o.b[0]; return o;
}
