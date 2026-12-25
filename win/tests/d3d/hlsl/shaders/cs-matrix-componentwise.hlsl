// stage cs
// models 4_0 4_1 5_0 5_1
// Operators work element by element, * too.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 512; float2x2 a = (float2x2)f[i], b = (float2x2)f[15 - i]; int2x2 c = (int2x2)n[i]; PUT((float4)(a + b)) PUT((float4)(a * b))
    PUT((float4)(a - 1)) PUT((float4)(2 * a)) PUT((float4)(a / 4)) PUT((float4)-a) PUT(uint4((bool4)(a < b))) PUT(uint4((bool4)(a == a)))
    PUT((int4)(c & 255)) PUT((int4)(c >> 4)) PUT((int4)~c) PUT((int4)(c % 7))
    a += b; PUT((float4)a) a *= 2; PUT((float4)a) a++; PUT((float4)a) PUT((float4)(a > b ? a : b)) PUT((float4)max(a, b)) PUT((float4)abs(b))
    PUT(uint4(all(a == a), any(a < b), 0, 0)) PUT((float4)min(a, 1))
    c <<= 1; PUT((int4)c) PUT((int4)(c + a))
}
