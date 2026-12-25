// stage cs
// models 4_0 4_1 5_0 5_1
// Bools lie as four bytes and count when any bit is set.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

cbuffer Own : register(b1) { bool a; bool3 b; bool4 c[3]; bool d[2]; bool2x2 e; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(uint4(a, b)) PUT(uint4(c[i % 3])) PUT(uint4(c[0] && c[1])) PUT(uint4(d[0], d[1], d[i & 1], !d[0])) PUT((uint4)(bool4)e)
    PUT(a ? 1.5 : 2.5) PUT(b.x + b.y + b.z + 0) PUT(uint4(a == true, b == b.zyx))
    if (c[2].x) { PUT(1) } else { PUT(2) }
}
