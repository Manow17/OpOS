// profile hs_5_0
struct V { float4 p : P; };

[domain("tri")]
[partitioning("integer")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(3)]
[patchconstantfunc("none")]
V main(InputPatch<V, 3> v, uint i : SV_OutputControlPointID) { return v[i]; }
