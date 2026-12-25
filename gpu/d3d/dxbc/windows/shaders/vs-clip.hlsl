// stage vs
// models 4_0 4_1 5_0 5_1
// Distances to clip and cull by.
#include "world.hlsl"

struct Out { float4 p : SV_Position; float4 clip : SV_ClipDistance0; float2 cull : SV_CullDistance0; float a : A; };
Out main(Vertex v, uint i : SV_VertexID) {
    Out r;
    r.p = float4(v.p.xy * 0.125, 0.5, 1);
    r.clip = float4(v.p.x, i - 16.0, -v.p.y, 1);
    r.cull = v.p.zw + 0.5;
    r.a = i * 0.5;
    return r;
}
