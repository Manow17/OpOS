// profile gs_5_0
// Anything beside anything, as chance has it.
struct X {
    linear noperspective float3 v0:T0_; nointerpolation row_major bool4x1 v1:T1_; float4 v2:SV_Position; linear noperspective float3 v3:T3_;
    uint v4:SV_ViewportArrayIndex; float3 v5:T5_; nointerpolation uint v6:T6_; uint v7:SV_RenderTargetArrayIndex; row_major float3x2 v8:T8_;
    float3 v9:SV_CullDistance; linear half4 v10:T10_; float1 v11:SV_ClipDistance;
};
struct A { float a:A; };

[maxvertexcount(1)]
void main(point X q[1], inout PointStream<A> s) { s.Append((A)0); }
