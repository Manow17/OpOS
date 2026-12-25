// stage cs
// models 4_0 4_1 5_0 5_1
// Bools in arithmetic, and all that turns into a bool.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; bool a = i & 1, b = i & 2; bool3 c = bool3(i & 4, i & 8, true); PUT(uint4(a + b, a - b, a * b, a + a + b))
    PUT(uint4(a & b, a | b, a ^ b, !a)) PUT(uint4(a && b, a || b, a == b, a != b)) PUT(float4(c, 0) + 0.5) PUT(float4(c * f[i].xyz, a * 1.5))
    PUT(uint4(c + c, a << 2)) PUT(uint4(!c, ~a)) bool d = 0.25; bool e = -0.0; bool g = 1e-30; bool h = 2; PUT(uint4(d, e, g, h))
    a = a + 1; b = b + b; PUT(uint4(a, b, a == true, b == true))
    a = i; a = a - 1; PUT(uint4(a, (bool)(i - 3), (bool)f[i].x, (int)(bool)i)) PUT(int4(-(int)a, -a, +b, a ? -1 : 1))
}
