// profile ps_4_0
TextureCubeArray t; SamplerState s; float4 main() : SV_Target { return t.Sample(s, 0); }
