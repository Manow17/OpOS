// profile ps_5_0 ps_5_1
struct S { float a; Texture2D t; };
S x[]; float4 main() : SV_Target { return x[2].t.Load(0); }
