// profile ps_5_0
cbuffer A { float4 a : packoffset(c1); float b; }; float4 main() : SV_Target { return a + b; }
