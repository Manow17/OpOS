// stage cs
// models 5_0 5_1
// asint, asuint, asfloat, asdouble and the halves, of all shapes.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; int4 b = n[i]; PUT(asint(a)) PUT(asuint(a) + 1) PUT(asfloat(b)) PUT(asfloat(asuint(a)).wzyx) PUT(asuint(b))
    PUT(asint(asuint(b) >> 1)) PUT(asfloat(0x3f800000)) PUT(asuint(1.5)) PUT(asint(a.xy).yxyx)
    uint2x2 m = asuint((float2x2)a); PUT((uint4)m) PUT(asfloat(asint(a.x) ^ 0x80000000))
    uint x, y; asuint(asdouble(b.x & 0x7fefffff, b.y & 0x7fefffff), x, y); PUT(uint4(x, y, 0, 0))
    uint2 p, q; asuint(double2(a.xy), p, q); PUT(uint4(p, q))
    double2 d = asdouble(p, q); PUT(((float2)d).xyxy) PUT(f16tof32(f32tof16(a))) PUT(f32tof16(a.zw).xyxy)
}
