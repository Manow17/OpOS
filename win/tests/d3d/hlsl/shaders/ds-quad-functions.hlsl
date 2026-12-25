// stage ds
// models 5_0 5_1
// inexact
// Points of a flat patch through functions that take the patch.
#include "world.hlsl"

struct C { float3 p : P; float2 u : U; };
struct K { float e[4] : SV_TessFactor; float i[2] : SV_InsideTessFactor; };
struct O { float4 p : SV_Position; float2 u : U; float3 n : N; };

float3 at(const OutputPatch<C, 4> c, float2 l) {
    return lerp(lerp(c[0].p, c[1].p, l.x), lerp(c[2].p, c[3].p, l.x), l.y);
}
float3 up(const OutputPatch<C, 4> c) { return cross(c[1].p - c[0].p, c[2].p - c[0].p); }

[domain("quad")]
O main(K k, float2 l : SV_DomainLocation, const OutputPatch<C, 4> c) {
    O o; o.p = float4(at(c, l), k.e[0]); o.u = lerp(c[0].u, c[3].u, l); o.n = up(c); return o;
}
