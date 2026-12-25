// profile ps_4_0
Texture2D t; SamplerState s; float4 main() : SV_Target { return t.Gather(s, 0); }
