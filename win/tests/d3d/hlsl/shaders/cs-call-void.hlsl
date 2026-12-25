// stage cs
// models 4_0 4_1 5_0 5_1
// Functions of no value, and calls whose value is not wanted.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static uint done = 0;
void nothing() { }
void maybe(bool x) { if (!x) return; done += 1; }
uint mark(uint x) { done = done * 2 + x; return x; }
void many(uint k) { [loop] for (uint j = 0; j < k; j++) maybe(j & 1); }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; nothing(); maybe(i & 1); PUT(done) mark(1); mark(i & 1); PUT(done)
    many(i); PUT(done) mark(mark(1) + mark(0)); PUT(done)
    f[i]; done; i + 1; PUT(done) ; ; { } { ; } PUT(done)
}
