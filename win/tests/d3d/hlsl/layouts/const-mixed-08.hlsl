// profile ps_5_0
// Anything behind anything, as chance has it.
struct S5 { float m4; };
struct S6 { S5 m3; };
struct S11 { bool m8; row_major bool1x3 m9; bool1 m10[4]; };
struct S21 { row_major bool2x1 m19; row_major float4x2 m20[1]; };
cbuffer B {
    float m0;
    float m1[3];
    S6 m2;
    S11 m7;
    row_major float3x4 m12;
    float m13;
    float3 m14;
    float m15;
    float2x2 m16[4];
    row_major float2x3 m17;
    S21 m18[1];
};
float4 main() : SV_Target { return (float)m1[0] + (float)m7.m8 + (float)m13 + (float)m15 + (float)m17._m00; }
