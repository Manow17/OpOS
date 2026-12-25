// profile ps_5_0
RWBuffer<float> a : register(u1);
[earlydepthstencil] float4 main(min16float2 x : X, float4 p : SV_Position, uint s : SV_SampleIndex) : SV_Target { a[0] = 1; return x.y + s; }
