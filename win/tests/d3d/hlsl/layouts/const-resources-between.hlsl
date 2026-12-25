// profile ps_5_0
// How textures inside structs and constant buffers move what stands behind them.
struct O { Texture2D t; };
struct P { float a; O o; float b; Texture2D t[2]; float c; O e[1]; };
struct E { P p; float d; SamplerState s; float2 f; };
cbuffer A { float a0; Texture2D a1; float a2; Texture2D a3[2]; float a4; O a5; float a6; O a7[2]; float a8; P a9; float a10; };
E g[2]; float h;
float4 main() : SV_Target { return a0 + a2 + a4 + a6 + a8 + a9.a + a9.b + a9.c + a10 + g[1].p.c + g[1].d + g[1].f.y + h + a1.Load(0) + a3[1].Load(0) + a5.t.Load(0) + a7[1].t.Load(0) + a9.e[0].t.Load(0) + g[1].p.o.t.Sample(g[0].s, 0); }
