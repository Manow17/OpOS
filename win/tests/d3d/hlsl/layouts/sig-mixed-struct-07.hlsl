// profile vs_5_0
// Structs in structs, as chance has it.
struct S1_ { int2 m10; nointerpolation float m11; };
struct S0_ { S1_ m8 : T9_; nointerpolation float m12; row_major float4x1 m13[2]; };
struct X { float4 m0 : T1_; int m2 : T3_; centroid float2 m4 : T5_; S0_ m6 : T7_; };
X main() { return (X)0; }
