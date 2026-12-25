// stage gs
// models 4_0 4_1 5_0 5_1
// A struct with methods and an array for the outputs.
#include "world.hlsl"

struct V { float4 p : SV_Position; float4 a : A; nointerpolation uint4 n : N; };

struct O {
    float4 p : SV_Position; float2 u[2] : U; void set(V v, float k) { p = v.p * k; u[0] = v.a.xy; u[1] = k; } float2 sum() { return u[0] + u[1]; }
};

[maxvertexcount(2)]
void main(point V v[1], inout PointStream<O> s) {
    O o; o.set(v[0], 2); s.Append(o); float2 t = o.sum(); o.set(v[0], 0.5); o.u[1] = t; s.Append(o);
}
