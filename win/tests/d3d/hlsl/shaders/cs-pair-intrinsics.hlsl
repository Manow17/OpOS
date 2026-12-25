// stage cs
// models 4_0 4_1 5_0 5_1
// Intrinsics whose arguments differ in type and size.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a = f[i].x; int b = n[i].x % 100; uint c = i; PUT(float4(max(a, b), min(a, c), max(b, 0.5), min(c, 2.5)))
    PUT(uint4(max(b, c), min(b, c), max(b, 3), min(c, 3))) PUT(clamp(a, b, b + 5)) PUT(clamp(b, 0, c)) PUT(max(f[i], a)) PUT(max(a, n[i] & 7))
    PUT(lerp(0, 8, a * 0.125)) PUT(lerp(b, c, 0.5)) PUT(dot(f[i].xy, n[i].xy & 7)) PUT(dot(n[i].xy & 7, f[i].xy)) PUT(step(b, a)) PUT(pow(2, 2))
    PUT(mad(c, 2, b)) PUT(mad(a, b, c)) PUT(abs(b)) PUT(sign(c))
}
