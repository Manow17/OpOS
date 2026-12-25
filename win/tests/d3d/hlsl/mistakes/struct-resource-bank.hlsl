// profile ps_5_0
struct S { float a; Texture2D t; float b; SamplerState s; };
S x : register(t3); float4 main() : SV_Target { return x.t.Sample(x.s, 0); }
