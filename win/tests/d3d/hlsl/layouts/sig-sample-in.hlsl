// profile ps_4_1 ps_5_0
struct X { sample float a : A; float b : B; sample float2 c : C; noperspective sample float d : D; };
float4 main(X x) : SV_Target { return x.a + x.b + x.c.y + x.d; }
