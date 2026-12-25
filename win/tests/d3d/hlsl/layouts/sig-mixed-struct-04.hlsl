// profile vs_5_0
// Structs in structs, as chance has it.
struct S2_ { noperspective float3 m12; nointerpolation float3 m13 : T14_; };
struct S1_ { float4 m2[2][2] : T3_; float m4[2] : T5_; int2 m6 : T7_; float2 m8 : T9_; };
struct S0_ { nointerpolation S1_ m1; S2_ m10 : T11_; float m15[3] : T16_; };
struct X { S0_ m0; nointerpolation float2 m17 : T18_; };
X main() { return (X)0; }
