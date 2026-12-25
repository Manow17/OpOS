// profile ps_5_0
// Members of constant buffers with registers of textures or samplers stand first, as those with packoffset.
struct S { float a; Texture2D t; float b; SamplerState s; };
struct O { Texture2D t; };
cbuffer B { float4 k : packoffset(c4); S x : register(t3) : register(s2); };
cbuffer C { float k2 : packoffset(c4); S x2 : register(t4); S y2 : register(t5); float l2 : packoffset(c1); S z2 : register(s5); };
cbuffer D { float h3 : packoffset(c1.y); Texture2D x3 : register(t6); };
cbuffer E { S x4 : register(s7); S y4 : register(t8); };
cbuffer F { float h5; S x5 : register(b3); float w5; };
float m; S x6 : register(t9); Texture2D q[2] : register(t10); S y6 : register(t12); float4 k6 : register(c4); float h6;
float4 main() : SV_Target { return x.b + k + k2 + x2.a + y2.b + l2 + z2.a + h3 + x4.b + y4.b + h5 + x5.b + w5 + m + x6.a + y6.b + k6 + h6 + x3.Load(0) + x.t.Sample(x.s, 0) + q[1].Load(0); }
