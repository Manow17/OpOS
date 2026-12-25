// profile ps_5_1
cbuffer B { float u; } cbuffer C { float v; } cbuffer E : register(b2, space1) { float x; } cbuffer F : register(b0, space1) { float y; } float z;
Texture2D t[4] : register(t3, space2); Texture2D r : register(t0, space2); SamplerState s : register(s1, space5);
float4 main() : SV_Target { return u + v + x + y + z + t[2].Sample(s, 0) + r.Load(0); }
