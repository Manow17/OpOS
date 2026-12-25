// profile ps_5_0
Texture2D a : register(t0); Texture2D b : register(t0); float4 main() : SV_Target { return a.Load(0) + b.Load(0); }
