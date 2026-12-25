// stage cs
// models 5_0 5_1
// Doubles in arrays that loops walk through, in structs and as results.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct D { double2 v[2]; int k; };
D make(double x) { D d; d.v[0] = double2(x, x * 2); d.v[1] = d.v[0].yx + 1; d.k = (int)abs(x); return d; }
double sum(D d) { return d.v[0].x + d.v[0].y + d.v[1].x + d.v[1].y; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; D d = make(f[i].x); PUT(float4((float2)d.v[0], (float2)d.v[1])) PUT((float)sum(d)) PUT(d.k)
    double t[4] = { 1, 2, 3, 4 }; double s = 0; for (uint k = 0; k < 4; k++) { t[k] *= i; s += t[k]; } PUT((float)s)
    double3 v = double3(1, i, 0.5L); PUT((float)dot((float3)v, 1))
    v.zx = v.xy; PUT(float4((float3)v, 0))
}
