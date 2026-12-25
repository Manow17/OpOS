// profile ps_5_0
// Anything behind anything, as chance has it.
struct S10 { float1 m8[4]; bool2 m9[4]; };
struct S13 { float2 m6; S10 m7[3][1]; int2 m11[2]; int m12; };
struct S22 { int m19; uint m20[3]; int2 m21; };
cbuffer B {
    row_major float1x4 m0;
    bool1 m1;
    float3 m2;
    bool3 m3;
    float1 m4;
    S13 m5;
    float4 m14;
    bool2 m15;
    int2 m16;
    bool m17[1];
    S22 m18;
    float m23;
};
float4 main() : SV_Target { return (float)m1.x + (float)m3.x + (float)m5.m6.x + (float)m15.x + (float)m17[0] + (float)m23; }
