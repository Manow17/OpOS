// profile ps_5_0
interface I { float get(); }; class C : I { float a; }; float4 main() : SV_Target { C c = (C)0; return c.a; }
