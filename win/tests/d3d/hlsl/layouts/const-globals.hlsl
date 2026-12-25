// profile ps_4_0 ps_5_0
float a; float3 b; Texture2D t; float c; static float d = 2; SamplerState s; const float f; uniform int2 g; extern bool h; static const float3 k = 1;
float4 main() : SV_Target { return t.Sample(s, b.xy) + a + f + d + k.x + h; }
