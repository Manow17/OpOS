// profile ps_5_0
cbuffer A { float a[2] : packoffset(c0.y); }; float4 main() : SV_Target { return a[1]; }
