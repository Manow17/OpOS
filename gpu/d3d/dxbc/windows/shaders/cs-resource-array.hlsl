// stage cs
// models 5_1
// inexact
// Arrays of textures, buffers and samplers by a computed index; as 5_0 with choices instead.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

#if __SHADER_TARGET_MINOR >= 1
SamplerState two[2] : register(s1);
SamplerComparisonState less[2] : register(s3);
Texture2D<float4> flat[10] : register(t3); // of which 0 and 9 are flat
Buffer<float4> many[1] : register(t0);
float4 pick(uint t, uint s, float2 uv, float mip) { return flat[t * 9].SampleLevel(two[s], uv, mip); }
float4 pick_any(uint t, uint s, float2 uv) { return flat[NonUniformResourceIndex(t * 9)].Gather(two[NonUniformResourceIndex(s)], uv); }
float4 load(uint t, int3 p) { return flat[t * 9].Load(p); }
float4 word(uint k) { return many[k & 0][k]; }
float compare(uint s, float2 uv, float d) { return flat[9].SampleCmpLevelZero(less[s], uv, d); }
uint3 size(uint t) { uint3 r; flat[t * 9].GetDimensions(0, r.x, r.y, r.z); return r; }
#else
float4 pick(uint t, uint s, float2 uv, float mip) {
    if (t) return float4(s ? td.SampleLevel(st, uv, mip) : td.SampleLevel(sl, uv, mip), 0, 0, 1);
    return s ? t2.SampleLevel(st, uv, mip) : t2.SampleLevel(sl, uv, mip);
}
float4 pick_any(uint t, uint s, float2 uv) { return t ? s ? td.Gather(st, uv) : td.Gather(sl, uv) : s ? t2.Gather(st, uv) : t2.Gather(sl, uv); }
float4 load(uint t, int3 p) { return t ? float4(td.Load(p), 0, 0, 1) : t2.Load(p); }
float4 word(uint k) { return tb[k]; }
float compare(uint s, float2 uv, float d) { return s ? td.SampleCmpLevelZero(sg, uv, d) : td.SampleCmpLevelZero(sc, uv, d); }
uint3 size(uint t) { uint3 a, b; t2.GetDimensions(0, a.x, a.y, a.z); td.GetDimensions(0, b.x, b.y, b.z); return t ? b : a; }
#endif
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float2 uv = float2(i * 0.125 + 0.0625, 0.4375);
    PUT(pick(0, i & 1, uv, 0))
    PUT(pick(i & 1, 1, uv, 1))
    PUT(load(i & 1, int3(i, 1, 0)))
    PUT(pick_any(1 - (i & 1), i >> 3, float2(0.421875, 0.34375)))
    PUT(float4(compare(i & 1, float2(0.34375, 0.71875), 0.5), 0, 0, 0))
    PUT(word(i))
    PUT(uint4(size(i & 1), 0))
}
