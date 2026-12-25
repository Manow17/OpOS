// profile ps_5_0
float4 main() : SV_Target { float s = 0; [unroll(1.5)] for (uint i = 0; i < 3; i++) s += i; return s; }
