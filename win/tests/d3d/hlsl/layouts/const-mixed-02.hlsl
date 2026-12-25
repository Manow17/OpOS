// profile ps_5_0
// Anything behind anything, as chance has it.
struct S13 { row_major uint1x3 m9; bool m10; row_major int3x1 m11; uint m12; };
struct S20 { bool2 m17; int4x2 m18; bool4 m19; };
struct S22 { int2 m15; S20 m16; uint4 m21[3]; };
cbuffer B {
    bool1 m0[3][1];
    float m1[1];
    int m2[4];
    float4 m3;
    float m4;
    row_major float1x1 m5;
    bool m6[1];
    float m7;
    S13 m8;
    S22 m14;
};
float4 main() : SV_Target { return (float)m1[0] + (float)m3.x + (float)m5._m00 + (float)m7 + (float)m14.m15.x; }
