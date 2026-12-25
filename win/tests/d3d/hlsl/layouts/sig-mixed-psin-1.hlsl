// profile ps_5_0
// Anything beside anything, as chance has it.
struct X {
    uint v0:SV_RenderTargetArrayIndex; noperspective row_major float3x2 v1:T1_; float4 v2:T2_; uint v4:SV_PrimitiveID; uint3 v5:T5_; float v6:T6_;
    linear centroid min16float2x2 v7:T7_; nointerpolation uint v8:T8_; noperspective half4 v9:T9_; min16float4 v10[3]:T10_;
    noperspective float4 v11:T11_; uint v3:SV_SampleIndex;
};
float4 main(X x):SV_Target { return 0; }
