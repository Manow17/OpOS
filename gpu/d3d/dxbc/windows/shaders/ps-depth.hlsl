// stage ps
// models 4_0 4_1 5_0 5_1
// Writing the depth.
#include "world.hlsl"

struct Out { float4 a : SV_Target0; float z : SV_Depth; };
Out main(Pixel p) {
    Out r;
    r.a = p.at.xyxy;
    r.z = (uint)p.at.x * 0.125 + (uint)p.at.y * 0.015625;
    return r;
}
