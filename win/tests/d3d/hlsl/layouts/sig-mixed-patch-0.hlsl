// profile hs_5_0
// Anything beside anything, as chance has it.
struct C { float4 p:P; };

struct X {
    sample float3 v11:T11_; linear noperspective float v3:T3_; half4 v6:T6_; float in_:SV_InsideTessFactor; sample noperspective float v10:T10_;
    linear float2 v5:T5_; float4 v0:SV_Position; linear centroid float4 v9:T9_; linear half4 v4[1]:T4_; float v8:T8_; float e[3]:SV_TessFactor;
    noperspective float3 v1:T1_; noperspective centroid float2 v2:SV_ClipDistance; uint v7:SV_RenderTargetArrayIndex;
};
X pc() { return (X)0; }

[domain("tri")]
[partitioning("integer")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(3)]
[patchconstantfunc("pc")]
C main(InputPatch<C,3> v) { return (C)0; }
