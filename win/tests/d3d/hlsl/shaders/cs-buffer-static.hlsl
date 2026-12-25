// stage cs
// models 4_0 4_1 5_0 5_1
// Static and const variables beside those of a buffer with the same shape.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

cbuffer Own : register(b0) { float4 a[2]; static const float s = 3; float b; };
static float4 c[2] = { a[0], a[1] };
static float d = b * 2;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(c[0]) c[1].x = 9; PUT(c[1]) PUT(a[1]) PUT(float4(d, s, b, 0))
    d += i; PUT(d) c[i & 1] = a[1 - (i & 1)] * 2; PUT(c[0]) PUT(c[1])
}
