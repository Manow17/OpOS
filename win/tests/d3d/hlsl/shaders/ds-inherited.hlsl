// stage ds
// models 5_0 5_1
// inexact
// Structs that go on from others on both sides.
#include "world.hlsl"

struct A { float3 p : P; };
struct C : A { float2 u : U; };
struct B { float4 at : SV_Position; };
struct O : B { float3 u : U; float2 cd : SV_ClipDistance; };
struct K { float e[3] : SV_TessFactor; float i : SV_InsideTessFactor; };

[domain("tri")]
O main(K k, const OutputPatch<C, 3> c, float3 l : SV_DomainLocation) {
    O o; o.at = float4(c[0].p * l.x + c[1].p * l.y + c[2].p * l.z, 1); o.u = float3(c[0].u, k.i); o.cd = l.xy; return o;
}
