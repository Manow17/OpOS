// profile ps_5_0
cbuffer A { float4 a : packoffset(c0); float b : packoffset(c0.y); }; float4 main() : SV_Target { return a + b; }
