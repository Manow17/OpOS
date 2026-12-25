// stage ds
// models 5_0 5_1
// inexact
// The constants and the outputs one by one as parameters.
#include "world.hlsl"

struct C { float2 p : P; nointerpolation uint2 n : N; };

[domain("isoline")]
void main(float e[2] : SV_TessFactor, float4 k : KK, float2 l : SV_DomainLocation, const OutputPatch<C, 2> c, out float4 p : SV_Position, out uint2 n : N) {
    p = float4(lerp(c[0].p, c[1].p, l.x), l.y, e[1]) + k; n = c[1].n + 1;
}
