// stage cs
// models 5_1
// One constant buffer as a structure; as 5_0 the plain one.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

#if __SHADER_TARGET_MINOR >= 1
struct Four { float4 a; float2 b; float2 c; float4 d[2]; };
ConstantBuffer<Four> two : register(b2);
#else
static struct { float4 a; float2 b; float2 c; float4 d[2]; } two = { g[0], g[1].xy, g[1].zw, g[2], g[3] };
#endif
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    PUT(two.a * i)
    PUT(float4(two.c, two.b))
    PUT(two.d[i & 1])
}
