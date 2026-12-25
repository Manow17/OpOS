// stage cs
// models 5_0 5_1
// The sizes of buffers, storage and textures of several samples; where the samples lie.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

RWStructuredBuffer<uint4> us : register(u1);
RWTexture2D<uint> u2 : register(u2);
RWBuffer<int> ub : register(u3);
RWTexture2DArray<float4> u2a : register(u6);
RWTexture3D<float> u3 : register(u7);
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint w, h, d, s; float x, y, z;
    tb.GetDimensions(w); tbu.GetDimensions(h); PUT(uint4(w, h, 0, 0))
    ts.GetDimensions(w, s); tr.GetDimensions(h); o.GetDimensions(d); PUT(uint4(w, s, h, d))
    us.GetDimensions(w, s); ub.GetDimensions(h); PUT(uint4(w, s, h, 0))
    u2.GetDimensions(w, h); PUT(uint4(w, h, 0, 0))
    u2a.GetDimensions(w, h, d); PUT(uint4(w, h, d, 0))
    u3.GetDimensions(x, y, z); PUT(float4(x, y, z, 0))
    tm.GetDimensions(w, h, s); PUT(uint4(w, h, s, 0))
    tma.GetDimensions(w, h, d, s); PUT(uint4(w, h, d, s))
    tm.GetDimensions(x, y, z); PUT(float4(x, y, z, 0))
    PUT(float4(tm.GetSamplePosition(i & 3), tma.GetSamplePosition(2)))
    PUT(float4(tm.GetSamplePosition(i), 0, 0)) // of samples that are not there: 0
}
