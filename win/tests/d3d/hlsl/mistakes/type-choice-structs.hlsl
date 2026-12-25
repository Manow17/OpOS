// profile ps_5_0
struct S { float a; }; float4 main(bool k : K) : SV_Target { S s = { 1 }, t = { 2 }; S u = k ? s : t; return u.a; }
