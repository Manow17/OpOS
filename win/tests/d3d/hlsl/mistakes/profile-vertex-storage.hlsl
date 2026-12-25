// profile vs_4_0
RWByteAddressBuffer o : register(u1); float4 main() : SV_Position { o.Store(0, 1); return 1; }
