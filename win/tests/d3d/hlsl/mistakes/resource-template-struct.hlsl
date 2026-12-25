// profile ps_5_0
struct S { float4 a; float4 b; }; Texture2D<S> t; float4 main() : SV_Target { return t.Load(0).a; }
