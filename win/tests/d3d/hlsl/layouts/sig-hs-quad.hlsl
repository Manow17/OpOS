// profile hs_5_0
struct V { float3 p : P; };
struct K { float3 a : A; float e[4] : SV_TessFactor; float i[2] : SV_InsideTessFactor; float b : B; float3 c[3] : C; float3 d : D; int2 f : F; nointerpolation float g : G; row_major float2x2 m : M; };
K pc() { return (K)1; }
[domain("quad")] [partitioning("integer")] [outputtopology("triangle_cw")] [outputcontrolpoints(4)] [patchconstantfunc("pc")]
V main(InputPatch<V, 4> v, uint i : SV_OutputControlPointID) { return v[i]; }
