// profile hs_5_0
// In patch constants everything may share, but the inner factor not with the outer ones.
struct V { float3 p : P; };

struct K {
    float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; float c : SV_ClipDistance; float2 q : SV_CullDistance; float a : A;
    float4 p : SV_Position; uint r : SV_RenderTargetArrayIndex; uint v : SV_ViewportArrayIndex; uint b : B;
};
K pc() { return (K)1; }

[domain("tri")]
[partitioning("integer")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(3)]
[patchconstantfunc("pc")]
V main(InputPatch<V, 3> v, uint i : SV_OutputControlPointID) { return v[i]; }
