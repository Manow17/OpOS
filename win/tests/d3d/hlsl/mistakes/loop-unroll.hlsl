// profile ps_5_0
float4 main(nointerpolation uint n : N) : SV_Target {
    float s = 0; [unroll] for (uint i = 0; i < n; i++) s += i; return s;
}
