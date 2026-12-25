// profile vs_5_0
// Structs in structs, as chance has it.
struct S4_ { int3 m16[2]; float3x1 m17; };
struct S3_ { float m14; S4_ m15; };
struct S2_ { int3 m9 : T10_; float3 m11[1]; };
struct S1_ { row_major float3x3 m3; float3 m4[3]; nointerpolation float3 m5; nointerpolation float4 m6; };
struct S0_ { S1_ m1 : T2_; S2_ m7[1] : T8_; };
struct X { S0_ m0; noperspective S3_ m12[3] : T13_; };
X main() { return (X)0; }
