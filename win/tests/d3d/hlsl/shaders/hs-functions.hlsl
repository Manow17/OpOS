// stage hs
// models 5_0 5_1
// Constants made by functions that call functions, with loops over the control points.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };
struct C { float4 p : P; };
struct K { float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; float4 low : LOW; float4 high : HIGH; };
float factor(float4 a, float4 b) { float4 d = abs(a - b); return clamp(max(d.x, d.y), 1, 4); }

float4 low_(InputPatch<V, 3> v) {
    float4 r = v[0].p; for (uint j = 1; j < 3; j++) r = min(r, v[j].p); return r;
}

K constants(InputPatch<V, 3> v, const OutputPatch<C, 3> c) {
    K k; [unroll] for (uint j = 0; j < 3; j++) k.e[j] = factor(c[(j + 1) % 3].p, c[(j + 2) % 3].p); k.i = max(k.e[0], max(k.e[1], k.e[2]));
    k.low = low_(v); k.high = max(max(v[0].p, v[1].p), v[2].p); return k;
}

[domain("tri")]
[partitioning("integer")]
[outputtopology("triangle_cw")]
[outputcontrolpoints(3)]
[patchconstantfunc("constants")]
C main(InputPatch<V, 3> v, uint i : SV_OutputControlPointID) {
    C c; c.p = v[i].p * 0.5 + v[(i + 1) % 3].p * 0.25 + v[(i + 2) % 3].p * 0.25; return c;
}
