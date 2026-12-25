// profile vs_5_0
// The first member of every struct begins a register; a struct's semantic counts over its members.
struct A { float a; float2 b; };
struct B { float a; float2 b[2]; row_major float2x2 m; int k; };
struct X { float p : P; A s : T; float c : C; B t : T3; float d : D; A u[3] : U; float e : E; };
X main() { return (X)0; }
