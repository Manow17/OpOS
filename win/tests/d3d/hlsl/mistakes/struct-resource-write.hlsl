// profile ps_5_0
struct S { float a; Texture2D t; float b; SamplerState s; };
S x; float4 main() : SV_Target { x.t = x.t; return x.a; }
