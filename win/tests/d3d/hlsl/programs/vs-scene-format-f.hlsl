// stage vs
// models 5_0
// inexact
#include "../../../../gpu/scenes/windows/common.hlsl"
#include "../../../../gpu/scenes/windows/vertex.hlsl"
struct Given { float4 p : P; uint4 n : N; };
Color main(Given g) { return v_format_f(g.p, g.p.wzyx); }
