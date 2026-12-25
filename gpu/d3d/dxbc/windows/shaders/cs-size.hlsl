// stage cs
// models 4_0 4_1 5_0 5_1
// The sizes of textures, as integers and as floats.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint w, h, d, m; float x, y, z, l;
    uint k = i & 3;
    t2.GetDimensions(w, h); PUT(uint4(w, h, 0, 0))
    t2.GetDimensions(k, w, h, m); PUT(uint4(w, h, m, 0))
    t2.GetDimensions(k, x, y, l); PUT(float4(x, y, l, 0))
    t2.GetDimensions(i, w, h, m); PUT(uint4(w, h, m, 0)) // of mips that are not there: 0
    t2a.GetDimensions(k, w, h, d, m); PUT(uint4(w, h, d, m))
    t2a.GetDimensions(k, x, y, z, l); PUT(float4(x, y, z, l))
    t3.GetDimensions(k, w, h, d, m); PUT(uint4(w, h, d, m))
    t3.GetDimensions(x, y, z); PUT(float4(x, y, z, 1))
    tc.GetDimensions(k, w, h, m); PUT(uint4(w, h, m, 0))
    t1.GetDimensions(k, w, m); PUT(uint4(w, m, 0, 0))
    t1a.GetDimensions(k, x, y, l); PUT(float4(x, y, l, 0))
    td.GetDimensions(x, y); PUT(float4(x, y, 1 / x, 0.5 / y))
#if __SHADER_TARGET_MAJOR >= 5 || __SHADER_TARGET_MINOR >= 1
    tca.GetDimensions(k, w, h, d, m); PUT(uint4(w, h, d, m))
#endif
}
