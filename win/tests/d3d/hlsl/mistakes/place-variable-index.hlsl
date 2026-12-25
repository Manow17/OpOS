// profile ps_5_0
float4 main(float4 a : A, nointerpolation uint k : K) : SV_Target { a[k] = 1; return a; }
