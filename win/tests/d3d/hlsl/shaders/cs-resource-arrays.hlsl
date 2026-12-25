// stage cs
// models 5_0 5_1
// Arrays of textures and samplers, by constants and in unrolled loops.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

Texture2D<float4> many[2] : register(t3);
SamplerState ways[2] : register(s0);

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(many[0].Load(uint3(i & 7, 2, 0)))
    float4 r = 0; for (uint k = 0; k < 2; k++) r += many[0].SampleLevel(ways[0], float2(i + 0.5, k + 0.5) / 16, k) * (k + 1); PUT(r)
    PUT(many[0].SampleLevel(ways[0], 0.3, 1))
}
