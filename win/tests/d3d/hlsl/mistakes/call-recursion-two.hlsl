// profile ps_5_0
float g(float a);
float f(float a) { return g(a); }
float g(float a) { return f(a); }
float4 main() : SV_Target { return f(3); }
