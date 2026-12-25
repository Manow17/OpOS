// stage ps
// models 5_0 5_1
// samples 4
// Counting the samples that are covered, and giving back others.
#include "world.hlsl"

float4 main(Pixel p, uint c : SV_Coverage, out uint m : SV_Coverage) : SV_Target {
    uint t = 0; for (uint j = 0; j < 4; j++) if (c >> j & 1) t += j + 1; m = c & ((uint)p.at.x + 1); return float4(t, c, countbits(c), 1);
}
