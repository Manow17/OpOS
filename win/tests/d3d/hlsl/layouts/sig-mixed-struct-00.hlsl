// profile vs_5_0
// Structs in structs, as chance has it.
struct S0_ { float4 m4[1]; float4 m5; float3 m6; float3 m7; };
struct X { nointerpolation row_major float1x1 m0[3] : T1_; centroid S0_ m2[2] : T3_; int2 m8[3] : T9_; };
X main() { return (X)0; }
