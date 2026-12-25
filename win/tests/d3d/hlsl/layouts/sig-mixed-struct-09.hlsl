// profile vs_5_0
// Structs in structs, as chance has it.
struct S3_ { int4x3 m15; int3 m16; };
struct S2_ { int3 m11; float3 m12[1]; noperspective float4x2 m13[2]; };
struct S1_ { nointerpolation float3 m8; S2_ m9; noperspective S3_ m14; };
struct S0_ { centroid float m2; noperspective float m3[3]; };
struct X { S0_ m0 : T1_; float4 m4 : T5_; S1_ m6 : T7_; float4x4 m17[2] : T18_; };
X main() { return (X)0; }
