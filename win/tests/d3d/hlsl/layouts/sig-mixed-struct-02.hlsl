// profile vs_5_0
// Structs in structs, as chance has it.
struct S0_ { float2x1 m2; };
struct X { S0_ m0 : T1_; float2x3 m3[2][2] : T4_; noperspective float3x1 m5 : T6_; };
X main() { return (X)0; }
