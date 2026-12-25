// profile ps_5_0
cbuffer B { float4 a; }; float4 main() : SV_Target { a.x = 2; return a; }
