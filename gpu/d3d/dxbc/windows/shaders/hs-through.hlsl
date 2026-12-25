// stage hs
// models 5_0 5_1
// The control points go through as they are (no phase of their own); each factor from an instance of one phase.
#include "world.hlsl"
struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct K {
    float edge[4] : SV_TessFactor;
    float inside[2] : SV_InsideTessFactor;
    float4 corner[2] : CORNER;
};
K constants(InputPatch<V, 4> v, uint id : SV_PrimitiveID) {
    K k;
    for (uint i = 0; i < 4; i++) k.edge[i] = 1.25 + (n[i].x & 3) * 0.5 + (id & 3);
    for (i = 0; i < 2; i++) k.inside[i] = id == 5 ? -1 : 2.25 + f[id][i];
    k.corner[0] = v[id & 3].p;
    k.corner[1] = v[v[0].n.x & 3].a;
    return k;
}
[domain("quad")]
[partitioning("fractional_odd")]
[outputtopology("triangle_ccw")]
[outputcontrolpoints(4)]
[patchconstantfunc("constants")]
V main(InputPatch<V, 4> v, uint i : SV_OutputControlPointID) { return v[i]; }
