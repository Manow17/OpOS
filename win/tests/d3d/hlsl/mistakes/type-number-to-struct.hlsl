// profile ps_5_0
struct S { float a; }; float4 main() : SV_Target { S s = 1.0; return s.a; }
