// profile ps_5_0
// A warning only.
float4 main(float a : A) : SV_Target { [quickly] if (a > 0) return 1; return 2; }
