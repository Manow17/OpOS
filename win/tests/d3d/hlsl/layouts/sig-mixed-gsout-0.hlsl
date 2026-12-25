// profile gs_5_0
// Anything beside anything, as chance has it.
struct X {
    linear noperspective float4 v0:SV_Position; float v1:T1_; noperspective sample float2 v2[1]:T2_; centroid float4 v3:T3_;
    sample noperspective float4 v4:T4_; nointerpolation min16uint2 v5:T5_; noperspective half4x4 v6:T6_; sample noperspective float3 v7:T7_;
    nointerpolation float3 v8:T8_; linear float v9:T9_; sample noperspective row_major half1x2 v10:T10_; uint v11:SV_RenderTargetArrayIndex;
};

[maxvertexcount(1)]
void main(point float4 q[1]:Q, inout PointStream<X> s) { s.Append((X)0); }
