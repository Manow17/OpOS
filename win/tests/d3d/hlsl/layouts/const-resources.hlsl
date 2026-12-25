// profile ps_5_0
// Textures and samplers inside structs.
struct S { float a; Texture2D t; float b; SamplerState s; };
struct R { float a; Texture2D t[2]; float b; };
cbuffer B { S x; float c; };
R y; Texture2D q; R z[2];
float4 main() : SV_Target { return x.t.Sample(x.s, x.a) + c + y.t[1].Load(0) + q.Load(0) + z[1].t[0].Load(0) + z[1].b; }
