// stage hs
// models 5_0 5_1
// Constants set in branches and loops, some of them again.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct C { float4 p : P; nointerpolation uint q : Q; };
struct K { float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; float2 r : R; };

K constants(InputPatch<V, 3> v, const OutputPatch<C, 3> c, uint id : SV_PrimitiveID) {
    K k = (K)1; if (id & 1) { k.e[0] = 3; k.r = c[0].p.xy; } else { k.i = 2; k.r = v[1].a.zw; if (id & 2) k.e[1] = 2; } uint t = 0;
    [loop] for (uint j = 0; j < id; j++) t += j; k.r.y += t; return k;
}

[domain("tri")]
[partitioning("fractional_odd")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(3)]
[maxtessfactor(16)]
[patchconstantfunc("constants")]
C main(InputPatch<V, 3> v, uint i : SV_OutputControlPointID, uint id : SV_PrimitiveID) {
    C c; c.p = 0; [loop] for (uint j = 0; j <= i; j++) c.p += v[j].p; c.q = c.p.x > 0 ? id : i + 100; return c;
}
