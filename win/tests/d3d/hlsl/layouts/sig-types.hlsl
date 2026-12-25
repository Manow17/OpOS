// profile vs_4_0 vs_5_0
// Types that differ share; least precisions too.
struct X { min16float a : A; float b : B; half c : C; min10float d : D; min16int e : E; int f : F; min12int g : G; min16uint h : H; uint i : I; bool j : J; };
X main(X x) { return x; }
