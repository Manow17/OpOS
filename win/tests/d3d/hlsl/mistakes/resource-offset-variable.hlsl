// profile ps_5_0
Texture2D t; SamplerState s; float4 main(nointerpolation int2 k : K) : SV_Target { return t.Sample(s, 0, k); }
