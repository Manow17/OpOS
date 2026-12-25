// profile ps_5_0
void f(float &a) { a = 1; } float4 main() : SV_Target { float a; f(a); return a; }
