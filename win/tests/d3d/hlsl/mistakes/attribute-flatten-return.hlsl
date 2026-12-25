// profile ps_5_0
RWBuffer<float> b : register(u1); float4 main(float a : A) : SV_Target { [flatten] if (a > 0) b[0] = 1; return a; }
