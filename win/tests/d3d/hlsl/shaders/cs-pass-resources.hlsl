// stage cs
// models 5_0 5_1
// Resources and samplers as parameters of functions, through two calls.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float4 a(Texture2D<float4> t, SamplerState s, float2 p) { return t.SampleLevel(s, p, 0); }
float4 b(Texture2D<float4> t, uint2 p) { return t.Load(uint3(p, 1)) + a(t, sp, 0.25); }
uint c(ByteAddressBuffer q, uint k) { return q.Load(k * 4); }
float4 d(StructuredBuffer<Thing> q, uint k) { return q[k].a + q[k].c; }
void e(RWByteAddressBuffer q, uint at, uint4 v) { q.Store4(at, v); }
float4 g_(Buffer<float4> q, int k) { return q[k] - q.Load(k + 1); }
float h(Texture1D<float> t, SamplerState s) { return t.SampleLevel(s, 0.3, 0); }
uint l(Texture2D x, out uint high) { uint w; x.GetDimensions(w, high); return w; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(a(t2, sp, float2(i + 0.5, 0.5) / 16)) PUT(b(t2, uint2(i & 7, 1))) PUT(uint4(c(tr, i), c(tr, 5), 0, 0)) PUT(d(ts, i))
    e(o, at, i); at += 16; PUT(g_(tb, i)) PUT(h(t1, sp))
    uint q, r = l(t2, q); PUT(uint4(q, r, 0, 0))
}
