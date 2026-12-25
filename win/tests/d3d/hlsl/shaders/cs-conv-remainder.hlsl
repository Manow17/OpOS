// stage cs
// models 4_0 4_1 5_0 5_1
// The remainder of floats has the sign of the left side.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i], b = float4(1, 2, 0.5, 4), c = float4(-1, 0.25, -2, 8); PUT(a % b) PUT(a % c) PUT(-a % b) PUT(a % 2)
    PUT((a * 3) % b) PUT(fmod(a, b)) PUT(fmod(-a, c)) a %= b; PUT(a)
    a = 5 % b; PUT(a) PUT(float4(5.5 % 2, -5.5 % 2, 5.5 % -2, 7 % 4.0))
}
