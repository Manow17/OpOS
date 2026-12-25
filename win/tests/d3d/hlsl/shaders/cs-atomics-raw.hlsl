// stage cs
// models 5_0 5_1
// Atomics on a raw buffer as methods, each thread on its own word, so that the old value counts too.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint w[8]; uint k; for (k = 0; k < 8; k++) o.Store(at + k * 4, i * 17 + k); o.InterlockedAdd(at, 5, w[0]);
    o.InterlockedAnd(at + 4, 0x3c, w[1]); o.InterlockedOr(at + 8, 0xf000, w[2]); o.InterlockedXor(at + 12, 0xff, w[3]);
    o.InterlockedMin(at + 16, 60, w[4]); o.InterlockedMax(at + 20, 60, w[5]); o.InterlockedExchange(at + 24, 99, w[6]);
    o.InterlockedCompareExchange(at + 28, 24, 1, w[7]); at += 32; PUT(uint4(w[0], w[1], w[2], w[3])) PUT(uint4(w[4], w[5], w[6], w[7]))
    o.Store(at, i); o.InterlockedAdd(at, 3); o.InterlockedCompareStore(at, 7, 70); int v; o.Store(at + 4, -(int)i); o.InterlockedMin(at + 4, -3, v);
    o.Store(at + 8, v); o.InterlockedMax(at + 8, int(2));
}
