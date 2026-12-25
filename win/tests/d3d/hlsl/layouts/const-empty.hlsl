// profile ps_5_0
struct E {};
cbuffer Z {};
cbuffer B { E e; float a; E f[3]; float b; };
float4 main() : SV_Target { return a + b; }
