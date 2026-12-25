// stage cs
// models 5_0 5_1
// Doubles in functions, structs, arrays and choices.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct D { double a; double2 b; };
double sq(double x) { return x * x; }
void add(inout double x, double y) { x += y; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; D d; d.a = f[i].x; d.b = f[i].yz; PUT(float4((float)d.a, (float2)d.b, (float)sq(d.a)))
    add(d.a, d.b.y); PUT((float)d.a) double e[2] = { d.a, 0.25 }; e[i & 1] += 1; PUT(float4((float)e[0], (float)e[1], 0, 0))
    PUT((float)(d.a > d.b.x ? d.a : d.b.x)) PUT(((float2)min(d.b, 1.5L)).xyxy) PUT((float)max(d.a, -d.a)) PUT((float)abs(-d.b.x))
    d.b[0] = 5; PUT(((float2)d.b).yxyx) double2x2 m = { 1, 2, 3, i }; PUT((float)m[1][1]) PUT(float4((float2)m[1], 0, 0))
    uint4 h = uint4(d.b < 2, d.b == 5); PUT(h) d.a++; PUT((float)-d.a)
    if (d.a > 1) d.a *= 3; PUT((float)d.a)
}
