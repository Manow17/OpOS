// profile ps_5_0
// Anything behind anything, as chance has it.
struct S7 { min12int m4; min12int m5; bool m6; };
struct S8 { row_major float1x2 m1; min16float3x4 m2; S7 m3[4]; };
struct S13 { double m12; };
struct S22 { min16float3 m19; float m20; min16uint4 m21; };
struct S23 { row_major int1x3 m17[2]; S22 m18; };
struct S30 { bool2 m28[3][2]; float4 m29[1]; };
struct S32 { S30 m27; min16uint3x3 m31; };
struct S37 { row_major min16float2x2 m35; double m36[2][1]; };
cbuffer B {
    S8 m0;
    min10float m9[2];
    row_major min16uint1x2 m10;
    S13 m11[4];
    bool4 m14[1][1];
    float1 m15[1];
    S23 m16;
    min12int m24[4];
    float1x4 m25;
    S32 m26;
    min16float2x2 m33;
    S37 m34;
};
float4 main() : SV_Target { return (float)m9[0] + (float)m11[0].m12 + (float)m15[0].x + (float)m24[0] + (float)m26.m27.m28[0][0].x + (float)m34.m35._m00; }
