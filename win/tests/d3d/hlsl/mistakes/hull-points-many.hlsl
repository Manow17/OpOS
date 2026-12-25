// profile hs_5_0
struct V { float4 p : P; };
struct K { float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; };
K k() { return (K)1; }

[domain("tri")]
[partitioning("integer")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(33)]
[patchconstantfunc("k")]
V main(InputPatch<V, 3> v, uint i : SV_OutputControlPointID) { return v[0]; }
