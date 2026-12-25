// stage cs
// models 5_0 5_1
// Structured buffers: reads of parts, by computed index and offset, past the end.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

RWStructuredBuffer<uint4> us : register(u1);
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    PUT(ts[i].a)
    Thing t = ts[(i * 5 + 1) & 31];
    PUT(uint4(t.b, asuint(t.c)))
    PUT(float4(ts[i].a.w, ts[i + 1].a[i & 3], ts[2].c, ts[i + 16].a.y))
    PUT(ts[i].b.zxyz)
    PUT(ts[i + 24].a)
    PUT(uint4(ts[1000 + i].b, ts[0x1000000 + i].b.x) + i) // no further out: WARP's addresses wrap around
    PUT(us[i])
    PUT(us[i + (i & 4) * 4 + 56].wzyx) // half of them past the end
    us[i + 16] = n[i];
    us[i + 32].y = i;
    us[i + 32].wz = n[i].xy;
    us[i + 60] = 7; // most of them past the end
    AllMemoryBarrierWithGroupSync();
    PUT(us[(i & 8) + 16 + (i + 1) % 8])
    PUT(us[(i & 8) + 32 + (i + 1) % 8])
}
