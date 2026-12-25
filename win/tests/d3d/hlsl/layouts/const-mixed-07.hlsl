// profile ps_5_0
// Anything behind anything, as chance has it.
struct S6 { row_major float3x1 m5; };
struct S11 { uint3 m9; float m10; };
struct S13 { S6 m4; float m7; S11 m8[3]; bool m12; };
struct S16 { float2x2 m15; };
struct S23 { float3 m22; };
struct S26 { bool m20[1]; S23 m21; row_major float4x2 m24[3]; float m25; };
cbuffer B {
    float1 m0[1][3];
    bool m1[4];
    float m2;
    S13 m3[1][1];
    S16 m14;
    int m17;
    float3 m18;
    S26 m19;
    float1x4 m27[1];
    bool m28;
};
float4 main() : SV_Target { return (float)m1[0] + (float)m3[0][0].m4.m5._m00 + (float)m17 + (float)m19.m20[0] + (float)m28; }
