// stage ps
// models 4_0 4_1 5_0 5_1
// Results put together in a switch in a loop.
#include "world.hlsl"

float4 main(Pixel p) : SV_Target {
    uint2 k = p.at.xy; float4 r = 0;
    for (uint j = 0; j < 4; j++) {
        switch ((k.x + j) % 4) { case 0: r.x += j + 1; break; case 1: r[j] += 10; break; case 2: r.z = r.x; break; default: r.w += k.y; break; }
    }
    return r;
}
