// profile ps_5_0
struct I { float4 a : A; float4 b; }; float4 main(I i) : SV_Target { return i.b; }
