// profile ps_5_0
Texture2D t[4]; SamplerState s; float4 main(nointerpolation uint k : K) : SV_Target { return t[k].Sample(s, 0); }
