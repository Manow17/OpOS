// profile ps_5_0
float4 main(nointerpolation uint k : K) : SV_Target {
    float a = 0; switch (k) { case 1: a = 1; break; case 1: a = 2; break; } return a;
}
