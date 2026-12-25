// profile ps_4_0 ps_5_0
tbuffer T : register(t3) { float a; float3 b[2]; float4x3 m; };
tbuffer U { float c; };
cbuffer C : register(b1) { float d; }
cbuffer D { float e; };
Texture2D x;
float4 main() : SV_Target { return b[1].x + m._m32 + c + d + e + x.Load(0); }
