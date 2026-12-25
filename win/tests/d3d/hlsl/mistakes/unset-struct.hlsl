// profile ps_5_0
struct S { float a, b; }; float4 main() : SV_Target { S s; s.a = 1; return s.b; }
