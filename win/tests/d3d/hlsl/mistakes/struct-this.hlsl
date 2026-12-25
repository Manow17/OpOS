// profile ps_5_0
// fxc says nothing to this.
struct S { float a; float get() { return this.a; } }; float4 main() : SV_Target { S s = (S)0; return s.get(); }
