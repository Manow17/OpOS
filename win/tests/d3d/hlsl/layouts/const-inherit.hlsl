// profile vs_5_0
struct A { float a; };
struct B : A { float3 b; };
struct C : B { float4 c; float d; float sum() { return a + b.x + c.y + d; } };
cbuffer Q { C c; float e; B b[2]; float f; };
float4 main() : SV_Position { return c.sum() + e + b[1].b.z + f; }
