// profile ps_5_0
float4 main(nointerpolation uint k : K) : SV_Target {
    float a = 0; switch (k) { default: a = 1; break; default: a = 2; break; } return a;
}
