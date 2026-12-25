// stage hs
// models 5_0 5_1
// Constants computed from the control points (phases that fork and join); some patches have a factor of 0.
#include "world.hlsl"
struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct C { float3 p : P; uint2 n : N; };
struct K {
    float edge[3] : SV_TessFactor;
    float inside : SV_InsideTessFactor;
    precise float3 middle : MIDDLE;
    uint id : ID;
};
K constants(InputPatch<V, 3> v, const OutputPatch<C, 3> c, uint id : SV_PrimitiveID) {
    K k;
    for (uint i = 0; i < 3; i++) k.edge[i] = clamp(abs(c[i].p.x), 1, 6);
    if (id == 3) k.edge[1] = 0;
    k.inside = (k.edge[0] + k.edge[1] + k.edge[2]) * 0.5;
    k.middle = c[0].p + c[1].p + v[2].p.xyz;
    k.id = id ^ c[2].n.y;
    return k;
}
[domain("tri")]
[partitioning("integer")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(3)]
[patchconstantfunc("constants")]
C main(InputPatch<V, 3> v, uint i : SV_OutputControlPointID, uint id : SV_PrimitiveID) {
    C c;
    c.p = v[i].p.xyz + v[(i + 1) % 3].a.xyz * f[i].w;
    c.n = v[i].n.zw + uint2(i, id);
    return c;
}
