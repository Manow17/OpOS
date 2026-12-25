// profile ps_5_0
struct S { float2 a; float2 b; float2 c; float d; };
struct X { S s : A; float e : B; nointerpolation S t : C; };
float4 main(X x) : SV_Target { return x.s.b.y + x.t.c.x + x.t.d; }
