// stage ds
// models 5_0 5_1
// inexact
// A height from a texture and a buffer, as such shaders are used.
#include "world.hlsl"

struct C { float4 p : P; };
struct K { float e[4] : SV_TessFactor; float i[2] : SV_InsideTessFactor; float scale : SCALE; };

[domain("quad")]
float4 main(K k, float2 l : SV_DomainLocation, const OutputPatch<C, 4> c, uint id : SV_PrimitiveID, out float3 up : UP) : SV_Position {
    float4 p = c[0].p + float4(l * k.scale, 0, 0); float h = td.SampleLevel(sp, l, 0); p.z += h * f[id].x;
    up = float3(td.SampleLevel(sp, l + float2(0.0625, 0), 0) - h, 1, h); return p;
}
