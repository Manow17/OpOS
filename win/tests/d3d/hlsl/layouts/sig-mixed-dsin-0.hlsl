// profile ds_5_0
// Anything beside anything, as chance has it.
struct X {
    float4 v0:SV_CullDistance; float4 v1:SV_ClipDistance; float4 v2:SV_Position; float2 v3:T3_; linear float2 v4:T4_;
    noperspective sample float4x4 v5:T5_; float3 v6:T6_; uint v7:SV_RenderTargetArrayIndex; sample float v8:T8_; min16float v9:T9_;
    linear noperspective float4 v10:T10_; noperspective float4 v11[2]:T11_;
};
struct K { float e[3]:SV_TessFactor; float i:SV_InsideTessFactor; };

[domain("tri")]
float4 main(K k, const OutputPatch<X,3> c):P { return 0; }
