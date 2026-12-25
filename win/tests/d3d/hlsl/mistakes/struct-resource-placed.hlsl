// profile ps_5_0
struct S { float a; Texture2D t; float b; SamplerState s; }; struct O { Texture2D t; };
cbuffer B { S x : register(t3) : register(s2); float y; Texture2D z; O w; };
cbuffer C { float l : packoffset(c1); Texture2D t[2]; };
float4 main() : SV_Target { return x.b + undeclared; }
