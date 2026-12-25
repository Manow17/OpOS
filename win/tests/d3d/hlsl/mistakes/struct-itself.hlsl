// profile ps_5_0
struct S { float a; S b; }; float4 main() : SV_Target { S s = (S)0; return s.a; }
