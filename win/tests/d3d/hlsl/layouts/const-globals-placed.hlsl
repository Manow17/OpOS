// profile ps_5_0
float4x4 m : register(c2); float a; float b[3]; float c : register(c9); float2 d;
float4 main() : SV_Target { return m[0] + a + b[1] + c + d.x; }
