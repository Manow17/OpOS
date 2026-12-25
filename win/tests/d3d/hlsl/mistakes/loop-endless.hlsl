// profile ps_5_0
float4 main() : SV_Target { float s = 0; [unroll] for (uint i = 0; i < 1; i *= 2) s += 1; return s; }
