// stage ps
// models 4_0 4_1 5_0 5_1
// Old ways of writing that fxc still takes: other words for types, semantics in small letters.
#include "world.hlsl"

typedef vector<float, 4> V4;

V4 main(float4 at : sv_position, float4 a : a, noperspective float4 b : b, nointerpolation uint4 q : n, centroid float4 c : c0, sample float4 d : d0) : sv_target0 {
    matrix<float, 2, 2> m = { 1, 2, 3, 4 }; vector v = f[(uint)at.x]; return v + mul(m, floor(at.xy)).xyxy;
}
