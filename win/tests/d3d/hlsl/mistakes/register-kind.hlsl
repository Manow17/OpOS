// profile ps_5_0
// fxc says nothing to this.
Texture2D t : register(s0); SamplerState s; float4 main() : SV_Target { return t.Sample(s, 0); }
