// profile ps_5_0
struct S { float3 x; int y; float3x3 m; bool b; uint2 c[2]; };
StructuredBuffer<S> s; StructuredBuffer<float3> f; StructuredBuffer<float4x4> m; StructuredBuffer<uint> u; StructuredBuffer<uint2> u2; StructuredBuffer<bool> b;
float4 main() : SV_Target { return s[1].y + s[2].c[1].y + f[2].x + m[1]._m11 + u[0] + u2[1].y + b[1]; }
