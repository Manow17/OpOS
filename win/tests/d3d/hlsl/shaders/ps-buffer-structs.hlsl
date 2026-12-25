// stage ps
// models 4_0 4_1 5_0 5_1
// Tables of structs in a buffer indexed by the pixel.
#include "world.hlsl"

struct L { float3 at; float r; };
cbuffer Own : register(b0) { L l[4]; row_major float2x4 m; int last; };

float4 main(Pixel p) : SV_Target {
    uint2 k = p.at.xy; float4 r = 0; for (uint j = 0; j <= (k.x & 3); j++) { L q = l[(j + k.y) & 3]; r += float4(q.at * q.r, 1); }
    r.x += m[k.y & 1][k.x & 3]; return r;
}
