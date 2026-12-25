// stage cs
// models 5_0 5_1
// Doubles among floats and ints, exact all the way.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; double a = f[i].x, b = n[i].x & 1023; double c = 0.5L; double d = i; PUT(float4((float)a, (float)b, (float)(a + b), (float)(a * b)))
    PUT(float4((float)(a - c), (float)(a * 2), (float)(d + 0.25), (float)(1 + a))) PUT(uint4((int)abs(a), (uint)b, (int)-abs(a * c), (uint)(b + d)))
    PUT(uint4(a < b, a == a, b >= 100, (bool)a)) double2 e = double2(a, b); e.x += 1; e.yx = e; PUT(float4((float2)e, (float2)(e * 2)))
    a += i; a *= 2; a -= 1.5; PUT((float)a) uint x, y; asuint(b * 1048577.0L, x, y); PUT(uint4(x, y, 0, 0)) PUT((float)(double)(float)asdouble(x, y))
    PUT((float)(i & 1 ? a : b))
}
