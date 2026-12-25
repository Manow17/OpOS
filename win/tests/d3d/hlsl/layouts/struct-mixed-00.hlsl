// profile ps_5_0
// Structured buffers of anything, as chance has it.
struct S8 { double3x2 m7; };
struct S11 { float4x3 m10; };
struct S17 { double4x3 m13[2]; float3 m14[3]; row_major double2x4 m15; row_major float1x4 m16; };
struct S18 { S8 m6; S11 m9; S17 m12; };
struct S21 { float1 m20; };
struct Z {
    bool m0;
    row_major double4x3 m1[2][1];
    row_major float2x3 m2;
    double1x3 m3[4];
    row_major float2x4 m4;
    S18 m5;
    S21 m19;
};
StructuredBuffer<Z> b;
float4 main() : SV_Target { return (float)b[1].m0; }
