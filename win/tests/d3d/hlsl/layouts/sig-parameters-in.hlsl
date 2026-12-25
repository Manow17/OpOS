// profile ps_5_0
struct A { float a : A; }; struct B { float2 a : B; nointerpolation uint c : C; };
float4 main(float x : X, A a, B b, float y : Y, float4 p : SV_Position, uint z : Z) : SV_Target { return x + a.a + b.a.y + b.c + y + p.x + z; }
