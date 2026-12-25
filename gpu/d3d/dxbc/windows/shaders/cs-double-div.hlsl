// stage cs
// models 5_0 5_1
// inexact
// Division of doubles.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

void put2(double2 d) { uint4 w; asuint(d.x, w.x, w.y); asuint(d.y, w.z, w.w); PUT(w) } // for a double2 at once fxc mixes the words up
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    double2 a = f[i].xy, b = abs(f[15 - i].zw) + 0.75, c = b * 1.1L;
    PUT(float4(a / b, a / -c))
    PUT(float4(rcp(b), rcp(c)))
    PUT(float4(1 / b, 1 / c))
}
