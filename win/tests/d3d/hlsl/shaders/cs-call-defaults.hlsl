// stage cs
// models 4_0 4_1 5_0 5_1
// Parameters with default values.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float a(float x, float y = 2, float z = 3) { return x * 100 + y * 10 + z; }
static const int base = 4;
int b(int x = base * 2, int2 y = int2(1, 2)) { return x + y.x * 10 + y.y; }
float4 c(float4 x = { 1, 2, 3, 4 }) { return x; }
uint d(uint x = 1.5, bool y = 5) { return x + y; }
float e(float x, float2 y = 0.5);
float e(float x, float2 y) { return x + y.x + y.y; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(a(1), a(1, 5), a(1, 5, 7), a(f[i].x, i))) PUT(int4(b(), b(i), b(i, n[i].xy & 7), 0)) PUT(c()) PUT(c(f[i]))
    PUT(uint4(d(), d(i), d(i, false), 0)) PUT(float4(e(i), e(i, f[i].xy), 0, 0))
}
