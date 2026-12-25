// profile vs_5_0
struct X { float a : A; float2x2 b[2] : B; row_major float2x2 c[2] : C; float1x2 d : D; row_major float1x3 e[2] : E; float2 f : F; row_major float4x1 g : G; };
X main(X x) { return x; }
