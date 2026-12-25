// profile vs_5_0
// Structs in structs, as chance has it.
struct S2_ { float m14; float2 m15; centroid float3 m16; row_major float1x4 m17; };
struct S1_ { float m7[1] : T8_; int2 m9; };
struct S0_ { centroid S1_ m6; float m10; nointerpolation row_major float4x1 m11[1]; };
struct X { float1x2 m0[3] : T1_; row_major float2x3 m2 : T3_; S0_ m4 : T5_; S2_ m12 : T13_; };
X main() { return (X)0; }
