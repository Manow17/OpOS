// stage ps
// models 4_0 4_1 5_0 5_1
// The inputs through structs in structs, with members that have semantics of their own.
#include "world.hlsl"

struct Place { float4 at : SV_Position; };
struct Colour { float4 a : A; noperspective float4 b : B; };
struct All { Place p; Colour c; nointerpolation uint4 n : N; centroid float4 q : C; sample float4 d : D; };
uint2 where_(Place p) { return (uint2)p.at.xy; }

uint4 main(All x) : SV_Target {
    uint2 k = where_(x.p); All y = x; y.n.x += k.x; return uint4(k, y.n.x, x.n.w ^ k.y);
}
