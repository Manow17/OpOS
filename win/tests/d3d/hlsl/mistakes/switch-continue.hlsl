// profile ps_5_0
float4 main(nointerpolation uint k : K) : SV_Target {
    float a = 0; for (uint i = 0; i < 4; i++) { switch (k + i) { case 1: continue; default: a += 1; break; } } return a;
}
