// profile vs_5_0
struct A { float a : A; float2 b : B; };
struct B { float a; float b; };
struct X { nointerpolation float n : N; centroid float c : CC; noperspective A s; centroid B t : T; nointerpolation B u : U; noperspective float d : D; float e : E; };
X main() { return (X)0; }
