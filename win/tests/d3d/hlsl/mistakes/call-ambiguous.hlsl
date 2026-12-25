// profile ps_5_0
float f(float a, int b) { return 1; }
float f(int a, float b) { return 2; }
float4 main() : SV_Target { return f(1, 1); }
