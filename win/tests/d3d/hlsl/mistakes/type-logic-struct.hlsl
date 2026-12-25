// profile ps_5_0
struct S { float a; }; float4 main() : SV_Target { S s = { 1 }; return s + 1; }
