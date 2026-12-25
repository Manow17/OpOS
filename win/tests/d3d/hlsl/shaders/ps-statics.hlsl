// stage ps
// models 4_0 4_1 5_0 5_1
// Static variables begin anew for every pixel.
#include "world.hlsl"

static float total = 0;
static uint calls = 0;
void add(float v) { total += v; calls++; }

float4 main(Pixel p) : SV_Target {
    uint2 k = p.at.xy; for (uint j = 0; j < k.x; j++) add(k.y); if (k.y & 1) add(100); return float4(total, calls, k);
}
