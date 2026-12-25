// profile ps_5_0
Texture2DMS<float4, 129> t; float4 main() : SV_Target { return t.Load(0, 0); }
