// profile ps_5_0
struct S { float a; }; float f(S s) { return s.a; } float4 main() : SV_Target { return f(1.0); }
