// profile ps_5_0
// fxc says nothing to this.
RWBuffer<float> a : register(u8); float4 main() : SV_Target { a[0] = 1; return 1; }
