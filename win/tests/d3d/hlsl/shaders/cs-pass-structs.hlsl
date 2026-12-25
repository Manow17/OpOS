// stage cs
// models 5_0 5_1
// Resources inside structs and as local variables.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct Set { Texture2D<float4> t; SamplerState s; float2 scale; };
float4 take(Set q, float2 p) { return q.t.SampleLevel(q.s, p * q.scale, 0); }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; Set q; q.t = t2; q.s = sp; q.scale = float2(1, 0.5); PUT(take(q, float2(i + 0.5, 1) / 16))
    Buffer<float4> x = tb; PUT(x[i]) StructuredBuffer<Thing> y = ts; PUT(y[i].b.xyzz)
    Set r = q; r.scale = 0.25; PUT(take(r, 0.5)) RWByteAddressBuffer z = o; z.Store(at, 5);
}
