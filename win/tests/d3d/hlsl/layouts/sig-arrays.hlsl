// profile vs_4_0 vs_5_0
// Every element of an array begins a register; others may join it.
struct X { float a : A; float b[3] : B; float2 c : C; float2 d[2] : D; float e : E; float f[1] : F; float3 g : G; float h[2][2] : H; float2 i : I; };
X main(X x) { return x; }
