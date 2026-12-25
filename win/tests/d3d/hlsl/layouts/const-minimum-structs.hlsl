// profile ps_5_0
struct S { min16float a; float b; min16int2 c; };
cbuffer B { float x; S s; min16int y; S t; float z; S u[2]; min16uint w; struct { min10float p; } v; min10float q; };
float4 main() : SV_Target { return x + s.b + y + t.c.y + z + u[1].a + w + v.p + q; }
