// stage cs
// models 5_0 5_1
// Byte address buffers: one to four words, past the end and across it.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    PUT(tr.Load4(i * 4))
    PUT(uint4(tr.Load(i * 60), tr.Load3(1000 - i * 4)))
    PUT(uint4(tr.Load2(16 + (n[i].x & 0xfc)), tr.Load2(100)))
    PUT(tr.Load4(1012)) // the last word is past the end
    PUT(tr.Load4(1024 + i * 4))
    PUT(tr.Load4(0xfffffff0 - i * 16))
    PUT(tr.Load4(i * 64 + 8).wzyx)
    uint more = 4096 + i * 64;
    o.Store(more, i);
    o.Store2(more + 4, n[i].xy);
    o.Store3(more + 12, n[i].yzw);
    o.Store4(more + 24, f[i]);
    o.Store(16384 + i * 4, 1);
    o.Store4(16384 - 4 * i, n[i].x & 0); // zeros, whose tail falls off the end
    o.Store2(0xffffff00 + i * 4, 3);
    PUT(uint4(o.Load(more), o.Load3(more + 4)))
    PUT(o.Load4(more + 20))
    PUT(uint4(o.Load2(16384 + i * 4), o.Load(more + 60), 9))
    o.Store4(more + 48, o.Load4(more + 32) + 1);
}
