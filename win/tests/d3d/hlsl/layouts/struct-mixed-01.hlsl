// profile ps_5_0
// Structured buffers of anything, as chance has it.
struct S6 { uint m3; int1 m4; int2x1 m5; };
struct S10 { S6 m2[2]; row_major double3x1 m7[3]; float3 m8; uint2 m9[3][2]; };
struct S17 { float3 m15; float3 m16; };
struct S19 { S17 m14[1]; float1 m18; };
struct Z {
    float m0[4];
    S10 m1;
    float1x3 m11;
    float m12;
    S19 m13;
    double1x3 m20;
    float3x4 m21;
};
StructuredBuffer<Z> b;
float4 main() : SV_Target { return (float)b[1].m0[0]; }
