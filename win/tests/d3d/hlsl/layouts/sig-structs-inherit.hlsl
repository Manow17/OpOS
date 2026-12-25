// profile vs_5_0
struct A { float a : A; float2 b : B; };
struct B : A { float d : D; };
struct X : B { float2 e : E; float4 p : SV_Position; };
X main() { return (X)0; }
