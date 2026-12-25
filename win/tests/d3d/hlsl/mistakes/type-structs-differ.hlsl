// profile ps_5_0
struct S { float a; }; struct T { float2 a; }; float4 main() : SV_Target { S s = { 1 }; T t = s; return t.a.x; }
