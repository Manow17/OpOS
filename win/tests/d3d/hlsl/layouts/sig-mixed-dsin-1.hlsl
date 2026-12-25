// profile ds_5_0
// Anything beside anything, as chance has it.
struct X {
    uint v0:SV_RenderTargetArrayIndex; linear centroid float4 v1[2]:T1_; noperspective sample float4x1 v2:T2_; sample float3 v3:T3_;
    float4 v4:SV_Position; sample half2 v5[2]:T5_; nointerpolation min12int4 v6:T6_; nointerpolation int3 v7:T7_; linear float3 v8:T8_;
    nointerpolation row_major int1x4 v9:T9_; linear centroid float3 v10:SV_ClipDistance; uint v11:SV_ViewportArrayIndex;
};
struct K { float e[3]:SV_TessFactor; float i:SV_InsideTessFactor; };

[domain("tri")]
float4 main(K k, const OutputPatch<X,3> c):P { return 0; }
