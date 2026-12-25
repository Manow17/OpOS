// profile ds_5_0
// Anything beside anything, as chance has it.
struct X {
    float3 v0:T0_; noperspective sample row_major min16float2x2 v1:T1_; float3 v2:SV_CullDistance; float4 v3:SV_Position; linear float3 v4:T4_;
    row_major half1x1 v5:T5_; float3 v6:T6_; noperspective sample float v7:T7_; linear min16float4 v8:T8_; sample float v9:T9_;
    sample min16float v10:T10_; float2 v11:SV_ClipDistance;
};
struct K { float e[3]:SV_TessFactor; float i:SV_InsideTessFactor; };

[domain("tri")]
X main(K k) { return (X)0; }
