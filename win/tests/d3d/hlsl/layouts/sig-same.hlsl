// profile vs_5_0
// The same semantic twice.
struct X { float a : A; };
X main(float2 i : I, float2 j : I, out float b : A) { b = i.x; X x; x.a = j.y; return x; }
