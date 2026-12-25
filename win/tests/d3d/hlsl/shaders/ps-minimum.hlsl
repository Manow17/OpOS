// stage ps
// models 5_0 5_1
// Types of a least precision in and out of a pixel shader.
#include "world.hlsl"

min16float4 main(Pixel p) : SV_Target {
    min16float2 k = (min16float2)floor(p.at.xy); min16float4 c = (min16float4)f[(uint)k.x]; min16int j = (min16int)k.y; if (j > 3) c.xy = c.yx;
    c.z = k.x * k.y; c.w = j * 2; return c;
}
