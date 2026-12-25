// stage ds
// models 5_0 5_1
// inexact
// Branches on where the point lies, and loops over the control points.
#include "world.hlsl"

struct C { float4 p : P; };
struct K { float e[4] : SV_TessFactor; float i[2] : SV_InsideTessFactor; };
struct O { float4 p : SV_Position; uint k : K; };

[domain("quad")]
O main(K k, float2 l : SV_DomainLocation, const OutputPatch<C, 9> c) {
    O o; o.p = 0; o.k = 0; [loop] for (uint j = 0; j < 9; j++) { if (j == 4) continue; o.p += c[j].p * (j & 1 ? l.x : l.y); }
    if (l.x == 0) { o.k = 1; return o; } if (l.y == 0) o.k = 2; else if (l.x == 1 && l.y == 1) o.k = 3; o.p.w = k.i[1]; return o;
}
