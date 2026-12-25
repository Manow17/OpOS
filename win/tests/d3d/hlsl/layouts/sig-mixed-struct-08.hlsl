// profile vs_5_0
// Structs in structs, as chance has it.
struct S2_ { float2 m12[2]; float4x2 m13; float4 m14[2][2]; };
struct S1_ { float2 m7; float m8; };
struct S0_ { nointerpolation row_major float3x3 m4 : T5_; centroid S1_ m6; float m9[3]; nointerpolation S2_ m10[1]; };
struct X { nointerpolation float4x4 m0 : T1_; S0_ m2 : T3_; int4 m15 : T16_; row_major float4x3 m17 : T18_; };
X main() { return (X)0; }
