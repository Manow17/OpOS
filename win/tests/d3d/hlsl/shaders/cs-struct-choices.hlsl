// stage cs
// models 4_0 4_1 5_0 5_1
// Struct members through branches and loops.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct S { float4 a; uint k; bool on; };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; S s[3]; for (uint j = 0; j < 3; j++) { s[j].a = f[(i + j) & 15]; s[j].k = j; s[j].on = (i >> j) & 1; } S t = s[0];
    [loop] for (uint k = 1; k < 3; k++) if (s[k].on) t = s[k]; else t.a += s[k].a; PUT(t.a) PUT(uint4(t.k, t.on, 0, 0))
    if (t.on) { t.a = t.a.wzyx; if (t.k == 2) t.k = 9; } else t.on = true; PUT(t.a) PUT(uint4(t.k, t.on, s[i % 3].on, s[i % 3].k))
    [flatten] if (i > 7) s[1] = t; [branch] if (i & 4) s[2] = s[1]; PUT(s[2].a) PUT(s[1].a)
}
