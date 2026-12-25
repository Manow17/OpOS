// profile vs_5_0
struct A { float a; int2 b; };
struct C { A x; float y; A z[2]; float2 w; };
cbuffer B { float p; C q; float r; C s[2]; float t; A u; float v; };
float4 main() : SV_Position { return q.x.b.y + s[1].z[1].a + t + v; }
