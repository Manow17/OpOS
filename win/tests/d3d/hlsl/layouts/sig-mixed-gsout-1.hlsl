// profile gs_5_0
// Anything beside anything, as chance has it.
struct X {
    linear noperspective float3 v0:T0_; uint v1:SV_ViewportArrayIndex; float4x4 v2:T2_; sample noperspective float v3:T3_;
    linear centroid float3 v4:SV_CullDistance; nointerpolation int v5:T5_; float4 v6:SV_Position; noperspective centroid half4 v7:T7_;
    uint v8:SV_PrimitiveID; uint v9:SV_RenderTargetArrayIndex; centroid half2 v10[2]:T10_; nointerpolation row_major min12int3x3 v11:T11_;
};

[maxvertexcount(1)]
void main(point float4 q[1]:Q, inout PointStream<X> s) { s.Append((X)0); }
