// profile ps_5_0
// A warning only, if anything.
float4 main(float a : A) : SV_Target { [loop] if (a > 0) a = 1; return a; }
