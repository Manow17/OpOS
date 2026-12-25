// profile ps_5_0
struct S { float a; Texture2D t; float b; SamplerState s; };
S x[2]; int i; float4 main() : SV_Target { return x[i].b; }
