// profile vs_5_0
struct A { float z; float3 y; };
struct B { float a; A q[2]; int k; };
struct C { float x : X; float2 y : Y; };
struct X { B s[2] : T3; float c : C; C i; float d : D; };
X main() { return (X)0; }
