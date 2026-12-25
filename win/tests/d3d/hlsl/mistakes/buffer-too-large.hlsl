// profile ps_5_0
cbuffer A { float4 a[4097]; }; float4 main() : SV_Target { return a[4096]; }
