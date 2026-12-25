// A hull shader and what it says of the whole patch.
// run hs_6_0
// only
struct V { float4 p : SV_Position; float2 u : U; }; struct C { float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; float4 x : X; };
C patch(InputPatch<V, 3> v, OutputPatch<V, 3> o, uint k : SV_PrimitiveID) { C c; for (uint i = 0; i < 3; i++) c.e[i] = 1 + length(v[i].p.xy - o[(i + 1) % 3].p.xy); c.i = c.e[0] + k; c.x = v[0].p; return c; }

[domain("tri")] [partitioning("fractional_odd")] [outputtopology("triangle_cw")] [outputcontrolpoints(3)] [patchconstantfunc("patch")] [maxtessfactor(16)]
V main(InputPatch<V, 3> v, uint i : SV_OutputControlPointID, uint k : SV_PrimitiveID) { V o = v[i]; o.u += k; return o; }
