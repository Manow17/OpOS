// stage cs
// models 4_0 4_1 5_0 5_1
// half, fixed-point words of old and doubles written as floats, all worked out as float.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

half a(half x) { return x + 0.5h; }
half3 b(half3 x) { return x.zyx * 2; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; half4 v = f[i]; half2x2 m = { 1, 2, 3, i }; PUT(v) PUT(float4(a(v.x), b(v.xyz))) PUT((float4)m)
    half t[2] = { 1, i }; PUT(float4(t[i & 1], t[0], v.x + i, v.y * 0.5h))
}
