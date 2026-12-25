// stage cs
// models 4_0 4_1 5_0 5_1
// Variables outside of all buffers lie in one of their own, at b0 here.
#define NO_WORLD // whose buffers have the first registers
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float2 a;
float3 b;
float c[2];
float3x2 d;
static float e = 3;
uniform float4 g_;
extern int4 h;
const float k;
struct S { float x; float3 y; };
S s;
static const float t = 2;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(a, e, t)) PUT(b.xyzz) PUT(float4(c[0], c[1], c[i & 1], k)) PUT(float4(d[0], d[2])) PUT(g_) PUT(asuint(h))
    PUT(float4(s.x, s.y))
}
