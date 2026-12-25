// profile ps_5_0
float4 main() : SV_Target { float a[3] = { 1, 2, 3 }; float s = 0; for (int i = 0; i <= 3; i++) s += a[i]; return s; }
