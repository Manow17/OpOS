// stage hs
// models 5_0 5_1
// Two control points become five; lines, factors up to a limit of 8, in even fractions.
#include "world.hlsl"
struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct C { float4 p : P; int i : I; };
struct K {
    float edge[2] : SV_TessFactor;
    uint4 n : N;
};
K constants(InputPatch<V, 2> v, const OutputPatch<C, 5> c, uint id : SV_PrimitiveID) {
    K k;
    k.edge[0] = 1 + id % 3;
    k.edge[1] = abs(c[4].p.x) * 2 + 1;
    k.n = v[0].n + v[1].n;
    return k;
}
[domain("isoline")]
[partitioning("fractional_even")]
[outputtopology("line")]
[outputcontrolpoints(5)]
[maxtessfactor(8)]
[patchconstantfunc("constants")]
C main(InputPatch<V, 2> v, uint i : SV_OutputControlPointID) {
    C c;
    c.p = v[0].p + (v[1].p - v[0].p) * (i * 0.25);
    c.i = (int)i - 2;
    return c;
}
