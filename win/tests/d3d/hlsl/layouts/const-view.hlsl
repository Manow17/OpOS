// profile ps_5_1
struct S { float u; float2 v; float3x3 m; };
ConstantBuffer<S> c; ConstantBuffer<S> d[3] : register(b4); ConstantBuffer<S> e[7] : register(b10, space2);
cbuffer F : register(b0, space1) { float f; }
float4 main() : SV_Target { return c.u + d[1].v.y + e[5].m._m21 + f; }
