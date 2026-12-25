// profile hs_5_0
struct V { float4 p : P; };
struct K { float e[2] : SV_TessFactor; };
K k() { return (K)1; }

[domain("isoline")]
[partitioning("integer")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(3)]
[patchconstantfunc("k")]
V main(InputPatch<V, 3> v, uint i : SV_OutputControlPointID) { return v[i]; }
