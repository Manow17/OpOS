// profile ps_5_0
cbuffer A : register(b14) { float a; }; float4 main() : SV_Target { return a; }
