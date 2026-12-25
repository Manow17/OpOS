// profile hs_5_0
// Anything beside anything, as chance has it.
struct C { float4 p:P; };

struct X {
    float4 v0:T0_; linear centroid float2 v1:T1_; nointerpolation row_major bool4x4 v2:T2_; float4 v3:SV_Position; float1 v4:SV_ClipDistance;
    linear centroid row_major float3x1 v5:T5_; sample noperspective float v6:T6_; float3 v7:SV_CullDistance; nointerpolation uint3 v8[2]:T8_;
    float v9:T9_; sample min16float3 v10:T10_; sample noperspective float1x4 v11:T11_;
};
struct K { float e[3]:SV_TessFactor; float i:SV_InsideTessFactor; };
K pc() { return (K)0; }

[domain("tri")]
[partitioning("integer")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(3)]
[patchconstantfunc("pc")]
X main(InputPatch<C,3> v) { return (X)0; }
