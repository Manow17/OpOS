// profile ps_5_0
// Anything behind anything, as chance has it.
struct S5 { uint3 m1; float4 m2; bool m3; uint m4; };
struct S16 { uint m14[1]; float3 m15[3]; };
struct S19 { float2x3 m18; };
struct S21 { S16 m13; S19 m17; row_major bool4x2 m20; };
cbuffer B {
    S5 m0;
    float1 m6;
    uint2 m7;
    bool3 m8;
    float3 m9;
    bool m10;
    float4 m11[3];
    S21 m12[4];
};
float4 main() : SV_Target { return (float)m6.x + (float)m8.x + (float)m10 + (float)m12[0].m13.m14[0]; }
