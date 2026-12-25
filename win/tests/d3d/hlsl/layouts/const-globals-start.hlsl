// profile vs_5_0
float3 b : register(c0); float a; float4 c : register(c4); float3 d; float e; Buffer<float> t : register(t2);
float4 main() : SV_Position { return a + t[0]; }
