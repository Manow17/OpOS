// profile ps_5_0
// Anything behind anything, as chance has it.
struct S5 { double4 m2[1]; min10float3 m3; min12int m4; };
struct S13 { row_major min16uint4x2 m10[1][3]; min10float m11; row_major float3x4 m12; };
struct S20 { bool m18; int1 m19[4]; };
cbuffer B {
    float m0;
    S5 m1;
    float m6;
    min16uint1 m7;
    row_major min16uint2x3 m8;
    S13 m9;
    double2 m14;
    float3x2 m15;
    min16uint2 m16;
    S20 m17;
    int4 m21;
};
float4 main() : SV_Target { return (float)m1.m2[0].x + (float)m7.x + (float)m9.m10[0][0]._m00 + (float)m15._m00 + (float)m17.m18; }
