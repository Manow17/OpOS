// stage cs
// models 4_0 4_1 5_0 5_1
// Vectors and matrices made of parts of every type and size.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; int4 b = n[i] & 255; bool c = i & 1; PUT(float4(a.xy, b.xy)) PUT(float4(b.x, a.yzw)) PUT(float4(c, a.x, b.y, 1))
    PUT(float4(a.wzy, c)) PUT(int4(a.xy, b.zw)) PUT(int4(c, 2.75, a.x, i)) PUT(uint4(b.xyz, 7.5)) PUT(float4(float2(b.x, a.x), float2(c, i)))
    float2x2 m = float2x2(a.xy, b.xy); PUT(float4(m)) m = float2x2(a); PUT(float4(m))
    m = float2x2(a.x, b.yz, c); PUT(float4(m)) PUT(float4(float2x2(1, 2, 3, 4))) PUT(float4(a)) PUT(float4(b)) PUT((float4)i) PUT((int4)2.5)
}
