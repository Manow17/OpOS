// profile gs_5_0
// Anything beside anything, as chance has it.
struct X {
    float4 v0:SV_CullDistance; linear noperspective half v1:T1_; uint v2:SV_RenderTargetArrayIndex; noperspective half2 v3:T3_; linear float2 v4:T4_;
    float4 v5:T5_; min16float v6:T6_; linear centroid float2 v7:SV_ClipDistance; noperspective sample half3 v8:T8_;
    noperspective centroid float3 v9:T9_; linear float3x4 v10:T10_; uint v11:SV_ViewportArrayIndex;
};
struct A { float a:A; };

[maxvertexcount(1)]
void main(point X q[1], inout PointStream<A> s) { s.Append((A)0); }
