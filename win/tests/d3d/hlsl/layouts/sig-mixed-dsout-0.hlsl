// profile ds_5_0
// Anything beside anything, as chance has it.
struct X {
    float1 v0:SV_ClipDistance; linear half4 v1[3]:T1_; nointerpolation bool3 v2:T2_; noperspective min16float3 v3[1]:T3_;
    linear noperspective float4 v4:SV_CullDistance; uint v5:SV_ViewportArrayIndex; sample float2 v6:T6_; sample noperspective float v7:T7_;
    linear noperspective float1 v8[1]:T8_; float4 v9:SV_Position; half v10:T10_; nointerpolation bool2 v11:T11_;
};
struct K { float e[3]:SV_TessFactor; float i:SV_InsideTessFactor; };

[domain("tri")]
X main(K k) { return (X)0; }
