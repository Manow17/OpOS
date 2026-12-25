// profile ps_4_0
RWByteAddressBuffer o : register(u1); float4 main() : SV_Target { o.Store(0, 1); return 1; }
