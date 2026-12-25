// profile ps_5_0
struct S { float a; }; S f() { return 1.0; } float4 main() : SV_Target { return f().a; }
