// stage ps
// models 4_0 4_1 5_0 5_1
// An array and a matrix that lie in several targets.
#include "world.hlsl"

struct Out { float4 a[2] : SV_Target0; row_major float2x4 b : SV_Target2; };

Out main(Pixel p) {
    uint2 k = p.at.xy; Out o; for (uint j = 0; j < 2; j++) { o.a[j] = f[k.x + j] + k.y; o.b[j] = f[k.y + j].wzyx; } o.a[1].x = 5; o.b._m03_m13 = k;
    return o;
}
