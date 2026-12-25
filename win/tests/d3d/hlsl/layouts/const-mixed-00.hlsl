// profile ps_5_0
// Anything behind anything, as chance has it.
struct S2 { bool1 m1; };
struct S6 { float2x2 m5; };
struct S13 { float4 m12; };
struct S17 { min12int m15; float m16; };
struct S22 { float m19; int m20; min16uint1 m21; };
struct S23 { float m10; S13 m11; S17 m14; S22 m18; };
cbuffer B {
    S2 m0;
    double m3;
    S6 m4[1];
    int3 m7;
    double m8;
    S23 m9;
    bool4 m24;
    min12int m25[1];
};
float4 main() : SV_Target { return (float)m3 + (float)m7.x + (float)m9.m10 + (float)m25[0]; }
