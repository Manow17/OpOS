// profile ps_5_0
Texture2D t; SamplerState s; float4 main() : SV_Target { return t.Sample(s, 0, int2(8, 0)); }
