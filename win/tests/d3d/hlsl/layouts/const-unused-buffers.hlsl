// profile ps_4_0 ps_5_0
// Buffers of which nothing is used are gone, and take no register.
cbuffer A { float a; } cbuffer C { float c; } cbuffer D : register(b0) { float d; } cbuffer E : register(b2) { float e; } cbuffer F { float f; }
float z;
float4 main() : SV_Target { return c + f + z; }
