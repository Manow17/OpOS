// stage cs
// models 4_0 4_1 5_0 5_1
// Loops over floats and vectors that go on while any or all of them do.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 v = abs(f[i]); uint k = 0; [loop] while (any(v > 1)) { v = v > 1 ? v * 0.5 : v; k++; } PUT(v) PUT(k)
    float2 p = 0; [loop] for (float2 q = f[i].xy; dot(q, q) < 64; q += float2(1, 2)) p += q; PUT(p.xyxy)
    [loop] for (uint2 r = uint2(0, 5); all(r < 7); r.x += 2, r.y++) k += r.x; PUT(k)
    bool3 on = true; uint c = 0; [loop] do { on = on && uint3(c, c + 1, c + 2) < i; c++; } while (any(on)); PUT(uint4(on, c))
}
