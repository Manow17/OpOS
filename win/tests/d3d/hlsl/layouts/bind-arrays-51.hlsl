// profile ps_5_1
Texture2D t[4]; Texture2D w; Texture2D q[9] : register(t0, space3); SamplerState s[2]; Buffer<uint4> b[2]; float k;
float4 main(nointerpolation uint i : I) : SV_Target { return t[i & 3].Sample(s[i & 1], 0) + w.Load(0) + q[k].Load(0) + b[i & 1][2]; }
