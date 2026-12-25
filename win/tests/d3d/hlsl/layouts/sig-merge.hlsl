// profile vs_5_0
// Neighbours of one declared semantic become one entry.
struct A { float2 a; float b; int c; int2 d; nointerpolation float e; };
struct B { float3 a; float b; float4 c; float d; };
struct X { A s : A; float c : A9; B t : B4; float2 u : B8; };
X main(X x) { return x; }
