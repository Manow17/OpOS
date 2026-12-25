// stage cs
// models 4_0 4_1 5_0 5_1
// min and max that hold values in a range, in every order.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; int4 b = n[i]; PUT(max(min(a, 2), -2)) PUT(min(max(a, -1), 3)) PUT(max(-1, min(b, 1)))
    PUT(min(max((uint4)b, 3), 9)) PUT(clamp(a, -abs(a.w), abs(a.w))) PUT(max(0, a) - max(0, -a)) PUT(clamp(b, b.x, b.x))
    PUT(max(a.x, max(a.y, max(a.z, a.w)))) PUT(min(a, a.yzwx) == min(a.yzwx, a) ? 1 : 0)
}
