// stage cs
// models 4_0 4_1 5_0 5_1
// Nested branches.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float4 a = f[i];
    int4 k = n[i];
    uint r = 1;
    [branch] if (i & 1) {
        [branch] if (i & 2) r += 10;
        else { [branch] if (i & 4) r *= 7; else r = r * 5 + i; }
        r ^= i;
    } else [branch] if (i == 4) r = 99;
    else [branch] if (a.x < 0) { r += asuint(a.x); a.y = -a.y; }
    else { [branch] if (a.x > 0.5 && k.x != 0) a.z = 8; }
    PUT(uint4(r, 0, 0, 0))
    PUT(a)
    [branch] if (k.x) k.y++;
    [branch] if (!k.z) k.w = ~k.w;
    [branch] if (!(a.x >= a.y)) k.x = -k.x;
    PUT(k)
    float2 c = 0;
    [branch] if (i < 12) { c.x = tb[i].x; [branch] if (i > 3) { c.y = tb[i + 1].y; [branch] if (i > 7) c = c.yx; } }
    PUT(c.xyxy)
}
