// profile hs_5_0
// Anything beside anything, as chance has it.
struct C { float4 p:P; };

struct X {
    linear centroid float2 v9[3]:T9_; float4 v3:SV_Position; uint v0:SV_ViewportArrayIndex; float4 v11:SV_CullDistance;
    centroid float1 v7:SV_ClipDistance; float in_:SV_InsideTessFactor; nointerpolation int3 v4:T4_; sample noperspective float2x4 v5:T5_;
    centroid half v10:T10_; linear centroid float2x1 v2:T2_; linear noperspective float2 v8:T8_; float e[3]:SV_TessFactor;
    uint v1:SV_RenderTargetArrayIndex; noperspective sample float v6:T6_;
};
X pc() { return (X)0; }

[domain("tri")]
[partitioning("integer")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(3)]
[patchconstantfunc("pc")]
C main(InputPatch<C,3> v) { return (C)0; }
