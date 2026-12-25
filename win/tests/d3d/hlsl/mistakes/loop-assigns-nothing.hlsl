// profile ps_5_0
// A warning only.
float4 main() : SV_Target { float s = 0; for (uint i = 0; i > 5; i++) s += i; return s; }
