// stage vs
// models 5_0 5_1
// The numbers of the first vertex and of layers are only for later stages; here clip distances are an array.
#include "world.hlsl"

struct Out { float4 p : SV_Position; float c[2] : SV_ClipDistance; float3 d : D; };

Out main(Vertex v, uint i : SV_VertexID) {
    Out o; o.p = float4(v.p.xy * 0.125, 0.5, 1); for (uint k = 0; k < 2; k++) o.c[k] = v.p[k] + k; o.d = v.p.zwx; return o;
}
