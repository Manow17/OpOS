// profile ps_5_0
// Anything behind anything, as chance has it.
struct S9 { uint m5; float4 m6; uint2 m7; float4 m8; };
struct S12 { bool3 m3; S9 m4[3]; float2 m10[3]; uint2 m11[1]; };
struct S21 { float2x4 m17; float2 m18[3]; int1x2 m19; bool1 m20[3]; };
struct S25 { row_major float3x3 m24; };
cbuffer B {
    int4 m0;
    float3 m1;
    S12 m2;
    float4 m13;
    row_major float2x1 m14;
    row_major float4x1 m15;
    S21 m16;
    float m22;
    S25 m23;
};
float4 main() : SV_Target { return (float)m1.x + (float)m13.x + (float)m15._m00 + (float)m22; }
