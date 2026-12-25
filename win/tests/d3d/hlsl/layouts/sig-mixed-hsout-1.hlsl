// profile hs_5_0
// Anything beside anything, as chance has it.
struct C { float4 p:P; };

struct X {
    float4 v0:SV_Position; linear noperspective float4 v1:T1_; float3 v2:SV_CullDistance; float2 v3:SV_ClipDistance;
    centroid row_major min16float1x2 v4:T4_; sample half3x4 v5:T5_; linear centroid min16float4 v6:T6_; noperspective sample row_major half4x4 v7:T7_;
    linear noperspective row_major float1x4 v8:T8_; noperspective float4 v9:T9_; noperspective centroid float2 v10:T10_;
    linear centroid min16float v11:T11_;
};
struct K { float e[3]:SV_TessFactor; float i:SV_InsideTessFactor; };
K pc() { return (K)0; }

[domain("tri")]
[partitioning("integer")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(3)]
[patchconstantfunc("pc")]
X main(InputPatch<C,3> v) { return (X)0; }
