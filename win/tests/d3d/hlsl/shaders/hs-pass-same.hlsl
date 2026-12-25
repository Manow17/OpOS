// stage hs
// models 5_0 5_1
// The points go through as they are, but one part is changed, so that the shader needs its phase.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct K { float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; };
K constants() { return (K)2; }

[domain("tri")]
[partitioning("integer")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(3)]
[patchconstantfunc("constants")]
V main(InputPatch<V, 3> v, uint i : SV_OutputControlPointID) { V o = v[i]; o.n.y = i; return o; }
