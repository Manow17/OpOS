// profile ps_5_0
float f(float a) { if (a > 1) return 2; } float4 main(float a : A) : SV_Target { return f(a); }
