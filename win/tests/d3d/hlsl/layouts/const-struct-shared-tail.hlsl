// profile vs_5_0
// A struct's own tail holes, and what comes behind its short end.
struct A { float3 a; };
struct C { float4 a; float b; };
struct D { A x[2]; float y; };
cbuffer B { A a; float b; C c; float3 d; C e; float4 f; D g; float2 h; D i[2]; float j; };
float4 main() : SV_Position { return b + d.z + g.y + i[1].y + j; }
