// profile ps_5_0
struct A { float a; };
struct B { float b; };
struct S : A, B { float c; };
float4 main() : SV_Target { S s = (S)0; return s.c; }
