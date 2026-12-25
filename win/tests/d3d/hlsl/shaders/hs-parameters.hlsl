// stage hs
// models 5_0 5_1
// The constants as parameters, and an output struct with methods.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct C { float4 p : P; float2 u : U; void set(V v) { p = v.p.wzyx; u = v.a.xy; } };
struct K { float e[2] : SV_TessFactor; };

void constants(InputPatch<V, 2> v, uint id : SV_PrimitiveID, out float e[2] : SV_TessFactor, out float3 t : T) {
    e[0] = 2; e[1] = 1 + (id & 3); t = v[1].p.xyz;
}

[domain("isoline")]
[partitioning("integer")]
[outputtopology("point")]
[outputcontrolpoints(2)]
[patchconstantfunc("constants")]
C main(InputPatch<V, 2> v, uint i : SV_OutputControlPointID) { C c; c.set(v[i]); return c; }
