// profile ps_5_0
// Structured buffers of anything, as chance has it.
struct S4 { double3 m2; int m3; };
struct Z {
    float3 m0;
    S4 m1;
    float m5;
    row_major float4x2 m6;
    float m7;
    float3 m8[1];
    float1 m9;
};
StructuredBuffer<Z> b;
float4 main() : SV_Target { return (float)b[1].m0.x; }
