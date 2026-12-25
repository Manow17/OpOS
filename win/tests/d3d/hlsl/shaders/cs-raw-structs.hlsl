// stage cs
// models 5_0 5_1
// Structs written to a raw buffer by hand and read back in another form.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct S { float3 a; uint b; int2 c; };
void save(uint at, S s) { o.Store3(at, asuint(s.a)); o.Store(at + 12, s.b); o.Store2(at + 16, asuint(s.c)); }

S load(uint at) {
    S s; s.a = asfloat(o.Load3(at)); s.b = o.Load(at + 12); s.c = asint(o.Load2(at + 16)); return s;
}

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; S s = { f[i].xyz, i, n[i].xy }; save(at, s); uint from = at; at += 32; AllMemoryBarrier(); S t = load(from); t.a += 1;
    t.c.x = -t.c.x; save(at, t); at += 32; PUT(s.b + t.b)
}
