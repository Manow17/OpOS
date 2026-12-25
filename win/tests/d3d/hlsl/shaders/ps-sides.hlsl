// stage ps
// models 4_0 4_1 5_0 5_1
// Which side a triangle shows and its number, in branches.
#include "world.hlsl"

float4 main(Pixel p, uint id : SV_PrimitiveID, bool front : SV_IsFrontFace) : SV_Target {
    float4 r = f[id & 15]; if (front) { r.x = 1; } else r = -r; float s = front ? 2 : -2; r.y = s * id; r.z = !front; r.w = front + id * 2; return r;
}
