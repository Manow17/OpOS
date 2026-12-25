// profile vs_4_0 vs_5_0
// Each vector goes to the lowest free column, then to the lowest register.
struct X { float a : A; float2 b : B; float3 c : C; float d : D; float4 e : E; float3 f : F; float2 g : G; float h : H; float i : I; float2 j : J; float k : K; };
X main(X x) { return x; }
