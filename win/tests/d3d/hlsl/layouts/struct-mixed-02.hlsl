// profile ps_5_0
// Structured buffers of anything, as chance has it.
struct S4 { uint m1[4]; double3 m2; bool1x2 m3[4]; };
struct S10 { double m9; };
struct Z {
    S4 m0[3];
    uint1x2 m5[2];
    uint m6;
    float4 m7;
    S10 m8;
    row_major float2x2 m11;
    bool m12;
};
StructuredBuffer<Z> b;
float4 main() : SV_Target { return (float)b[1].m0[0].m1[0]; }
