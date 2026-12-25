// stage cs
// models 4_0 4_1 5_0 5_1
// any, all, isnan, isinf, isfinite, and on every type.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; int4 b = n[i]; float4 c = asfloat(uint4(0x7f800000, 0xff800000, 0x7fc00000, asuint(a.x))); c = i & 1 ? c : c.wxyz;
    PUT(uint4(isnan(c))) PUT(uint4(isinf(c))) PUT(uint4(isfinite(c))) PUT(uint4(any(a), all(a), any(b), all(b)))
    PUT(uint4(any(a.x), all(a.xy), any(b.zw & 1), all(a > -10)))
    PUT(uint4(any(bool3(0, 0, i & 1)), all(bool2(1, i & 1)), any((float2x2)a), all((int2x2)b)))
    PUT(uint4(isnan(a.x), isinf(c.x), isfinite(c.y), !isnan(c.z)))
}
