// profile ps_5_0
cbuffer A : register(b0) { float a; };
cbuffer B : register(b0) { float b; };
float4 main() : SV_Target { return a + b; }
