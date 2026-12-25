// profile ps_5_0
// Anything behind anything, as chance has it.
struct S7 { int m5[1]; float m6; };
struct S9 { S7 m4; bool1 m8; };
struct S14 { float m13[2]; };
struct S17 { row_major float4x3 m11; S14 m12[2]; float m15; bool m16; };
cbuffer B {
    row_major float3x3 m0;
    bool1x4 m1[3][2];
    uint3 m2[4];
    S9 m3[3];
    S17 m10[4];
    uint1 m18;
    row_major float2x1 m19;
    bool m20;
    float4 m21;
};
float4 main() : SV_Target { return (float)m1[0][0]._m00 + (float)m3[0].m4.m5[0] + (float)m18.x + (float)m20; }
