// stage ps
// models 4_0 4_1 5_0 5_1
// Ways that are all worked out and chosen from.
#include "world.hlsl"

float4 main(Pixel p) : SV_Target {
    uint2 k = p.at.xy; float4 a = f[k.x], b = f[k.y + 8]; [flatten] if (k.x > k.y) { a = b; b = a * 2; } else if (k.x == k.y) { a += b; }
    [flatten] switch (k.x & 3) { case 0: a.x = 1; break; case 1: b.y = 2; break; case 2: a = a.wzyx; break; } return a - b;
}
