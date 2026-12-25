// stage ps
// models 4_0 4_1 5_0 5_1
// A depth that is set in every way through the shader.
#include "world.hlsl"

struct Out { float4 a : SV_Target; float d : SV_Depth; };

Out main(Pixel p) {
    uint2 k = p.at.xy; Out o; o.a = k.x; if (k.x > 5) { o.d = 0.25; return o; } o.d = 0.5; if (k.y & 1) o.d += 0.125; o.a.w = o.d; return o;
}
