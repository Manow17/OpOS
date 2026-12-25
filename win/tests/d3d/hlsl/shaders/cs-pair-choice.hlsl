// stage cs
// models 4_0 4_1 5_0 5_1
// ?: between every two of the types.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; bool k = i & 1; float a = f[i].x; int b = (n[i].x & 63) - 32; uint c = i; bool d = n[i].z > 0;
    PUT(float4(k ? a : b, k ? b : a, k ? a : c, k ? c : a)) PUT(float4(k ? a : d, k ? d : a, k ? 1 : a, k ? a : 2))
    PUT(int4(k ? b : d, k ? d : b, k ? b : c, k ? c : b)) PUT(uint4(k ? c : d, k ? d : c, k ? 1 : c, k ? d : !d)) PUT((k ? b : c) > 0 ? 1 : 2)
    PUT((k ? b : c) / 2) PUT((k ? b : 1) / 2) PUT((k ? d : b) - 1) PUT(k ? 0.5 : 1) PUT(k ? 1 : 0.5)
}
