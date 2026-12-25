// profile ps_5_0
void f(inout float x) { x = 1; } float4 main() : SV_Target { const float a = 1; f(a); return a; }
