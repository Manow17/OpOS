// stage cs
// models 4_0 4_1 5_0 5_1
// Every pair of scalar types, by assignment.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a = f[i].x; int b = n[i].x; uint c = (uint)n[i].y; bool d = n[i].z > 0; float fa = a, fb = b, fc = c, fd = d;
    PUT(float4(fa, fb, fc, fd)) int ia = a, ib = b, ic = c, id = d; PUT(int4(ia, ib, ic, id))
    uint ua = abs(a), ub = b, uc = c, ud = d; PUT(uint4(ua, ub, uc, ud))
    bool ba = a, bb = b, bc = c, bd = d; PUT(uint4(ba, bb, bc, bd))
    ba = a * 0; bb = b * 0; bc = c * 0; bd = !d; PUT(uint4(ba, bb, bc, bd))
}
