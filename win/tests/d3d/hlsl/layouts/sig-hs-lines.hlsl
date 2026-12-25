// profile hs_5_0
struct V { float3 p : P; };
struct K { float e[2] : SV_TessFactor; float3 b : B; float3 c : C; float3 d : D; };
K pc(InputPatch<V, 1> v) { K k = (K)1; k.b = v[0].p; return k; }
[domain("isoline")] [partitioning("pow2")] [outputtopology("point")] [outputcontrolpoints(2)] [patchconstantfunc("pc")]
V main(InputPatch<V, 1> v, uint i : SV_OutputControlPointID) { V r = v[0]; r.p.x += i; return r; }
