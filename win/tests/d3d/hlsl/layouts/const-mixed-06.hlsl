// profile ps_5_0
// Anything behind anything, as chance has it.
struct S2 { row_major float4x2 m1; };
cbuffer B {
    S2 m0;
    double3 m3[1];
    int1 m4[3];
    min16float2x4 m5[1];
    bool m6[2][2];
    float1 m7[2];
    float2 m8[2];
    row_major double3x4 m9;
    float m10[1];
};
float4 main() : SV_Target { return (float)m3[0].x + (float)m5[0]._m00 + (float)m7[0].x + (float)m9._m00; }
