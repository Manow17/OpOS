// profile vs_5_0
// Structs in structs, as chance has it.
struct S2_ { row_major float4x3 m6; float3 m7; float2 m8; float4 m9; };
struct S1_ { float3x3 m2[2] : T3_; };
struct S0_ { S1_ m1; S2_ m4 : T5_; float2 m10[2][2] : T11_; };
struct X { noperspective S0_ m0; };
X main() { return (X)0; }
