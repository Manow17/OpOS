// profile vs_5_0
Texture2D t; SamplerState s; float4 main() : SV_Position { return t.Sample(s, 0); }
