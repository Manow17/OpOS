// stage ps
// models 4_0 4_1 5_0 5_1
// Which side, which triangle.
#include "world.hlsl"

uint4 main(Pixel p, uint prim : SV_PrimitiveID, bool front : SV_IsFrontFace) : SV_Target {
    uint4 r = uint4(prim, front, front ? 5 : 6, prim + 10);
    if (front) r.w += (uint)p.at.x;
    return r;
}
