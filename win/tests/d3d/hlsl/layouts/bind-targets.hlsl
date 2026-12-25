// profile ps_5_0
// Storage of a pixel shader comes behind its targets.
RWTexture2D<float> a; RWBuffer<float> b : register(u6); RWBuffer<float> c;
struct O { float4 a : SV_Target0; float4 b : SV_Target3; };
O main() { O o; o.a = a[uint2(0, 0)]; o.b = b[1]; c[1] = 2; return o; }
