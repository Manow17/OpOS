// profile ps_5_0
// Anything beside anything, as chance has it.
struct X {
    nointerpolation min16uint2 v0:T0_; uint v1:SV_ViewportArrayIndex; float3 v2:T2_; linear float v3:T3_; float3 v4:SV_CullDistance;
    centroid min16float4 v5:T5_; sample noperspective float3 v6[2]:T6_; centroid float4 v7:T7_; nointerpolation min16uint3 v8:T8_;
    sample noperspective float1 v9[3]:T9_; uint v10:SV_PrimitiveID; nointerpolation float2 v11:T11_;
};
float4 main(X x):SV_Target { return 0; }
