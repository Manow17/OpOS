// profile ps_4_0 ps_5_0
// Which registers resources get that have none.
Texture2D a; Texture2D b : register(t1); Texture2D c; Texture2D d[2]; Texture2D e : register(t6); Texture2D f[2]; Texture2D g; Buffer<float> h;
SamplerState i; SamplerState j[2]; SamplerState k : register(s2); SamplerState l[3];
float4 main() : SV_Target { return a.Sample(i, 0) + c.Sample(j[1], 0) + d[0].Sample(l[0], 0) + d[1].Load(0) + f[1].Load(0) + g.Load(0) + h.Load(1); }
