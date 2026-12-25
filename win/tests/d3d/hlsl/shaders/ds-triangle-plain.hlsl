// stage ds
// models 5_0 5_1
// inexact
// Nothing but the place, and a constant that is not used.
#include "world.hlsl"

struct C { float4 p : SV_Position; };
struct K { float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; float4 unused : UNUSED; };

[domain("tri")]
float4 main(K k, float3 l : SV_DomainLocation, const OutputPatch<C, 3> c) : SV_Position {
    return c[0].p * l.x + c[1].p * l.y + c[2].p * l.z;
}
