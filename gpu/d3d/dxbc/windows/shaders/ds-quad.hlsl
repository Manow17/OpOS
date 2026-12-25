// stage ds
// models 5_0 5_1
// inexact
// A smooth patch of 16 points.
#include "world.hlsl"
struct C { float3 p : P; };
struct K { float edge[4] : SV_TessFactor; float inside[2] : SV_InsideTessFactor; };
struct O { float3 p : P; float2 uv : UV; uint corner : CORNER; };
float4 weights(float t) {
    float s = 1 - t;
    return float4(s * s * s, 3 * s * s * t, 3 * s * t * t, t * t * t);
}
[domain("quad")]
O main(K k, float2 l : SV_DomainLocation, const OutputPatch<C, 16> c) {
    O o;
    float4 u = weights(l.x), v = weights(l.y);
    o.p = 0;
    for (uint i = 0; i < 16; i++) o.p += c[i].p * u[i & 3] * v[i >> 2];
    o.uv = l * float2(k.edge[0], k.inside[1]);
    o.corner = (l.x == 0 || l.x == 1) && (l.y == 0 || l.y == 1);
    return o;
}
