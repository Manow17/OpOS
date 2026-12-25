// profile ps_4_0 ps_5_0
// Every scalar type, and vectors that would cross a register.
cbuffer B { float a; float3 b; float2 c; float3 d; int e; uint f; bool g; int4 h; bool3 i; uint2 j; dword k; unsigned int l; };
float4 main() : SV_Target { return a + d.x + e + h.w + i.z + l; }
