// profile vs_5_0
// Anything beside anything, as chance has it.
struct X {
    noperspective float v0:T0_; float4 v1:SV_Position; float1 v2:SV_ClipDistance; sample float2 v3[3]:T3_; centroid float v4:T4_;
    uint v5:SV_RenderTargetArrayIndex; sample noperspective float2 v6:SV_CullDistance; sample min16float1 v7[1]:T7_; linear half3 v8:T8_;
    min16float v9:T9_; uint v10:SV_ViewportArrayIndex; noperspective centroid row_major float4x2 v11:T11_;
};
X main() { return (X)0; }
