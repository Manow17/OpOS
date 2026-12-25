// profile ps_5_0
float f(float a) { return a < 1 ? 1 : f(a - 1); } float4 main() : SV_Target { return f(3); }
