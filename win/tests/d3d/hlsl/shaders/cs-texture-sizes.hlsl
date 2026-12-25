// stage cs
// models 4_0 4_1 5_0 5_1
// GetDimensions in all its overloads, to uints and to floats.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint a, b, c, d; float e, g_, h; t2.GetDimensions(a, b); PUT(uint4(a, b, 0, 0))
    t2.GetDimensions(1, a, b, c); PUT(uint4(a, b, c, 0))
    t2.GetDimensions(1, e, g_, h); PUT(float4(e, g_, h, 0))
    t2a.GetDimensions(a, b, c); PUT(uint4(a, b, c, 0)) t2a.GetDimensions(1, a, b, c, d); PUT(uint4(a, b, c, d))
    t3.GetDimensions(a, b, c); PUT(uint4(a, b, c, 0)) t1.GetDimensions(a); PUT(a)
    t1a.GetDimensions(0, a, b, c); PUT(uint4(a, b, c, 0))
    tc.GetDimensions(a, b); PUT(uint4(a, b, 0, 0)) tu.GetDimensions(0, e, g_, h); PUT(float4(e, g_, h, 0))
#if __SHADER_TARGET_MAJOR < 5
    a = 64;
#else
    tb.GetDimensions(a);
#endif
    PUT(a)
}
