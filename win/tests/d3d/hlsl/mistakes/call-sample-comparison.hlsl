// profile ps_5_0
Texture2D t; SamplerState s; float4 main() : SV_Target { return t.SampleCmp(s, float2(0, 0), 1); }
