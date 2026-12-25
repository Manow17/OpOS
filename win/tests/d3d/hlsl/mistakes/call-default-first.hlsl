// profile ps_5_0
float f(float a = 1, float b) { return a + b; } float4 main() : SV_Target { return f(1, 2); }
