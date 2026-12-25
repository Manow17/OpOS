// stage ps
// models 4_0 4_1 5_0 5_1
// main without a result, all of whose values come out of parameters.
#include "world.hlsl"

void main(in Pixel p, out float4 a : SV_Target0, out uint2 b : SV_Target1, out int c : SV_Target2) {
    a = 0; b = (uint2)p.at.xy; if (b.x > 3) { a.xy = b; c = -1; } else { a.zw = b.yx; c = b.y; } a.y += 1; b.y *= c;
}
