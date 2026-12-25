// stage cs
// models 4_0 4_1 5_0 5_1
// Parts of vectors as places, in any order.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 v = f[i], w = f[15 - i]; v.zx = w.xy; PUT(v)
    v.wzyx = v; PUT(v) v.xy = v.yx; PUT(v) v.yzw = v.xyz; PUT(v)
    v.x = v.w; PUT(v) v.wy = float2(1, 2); PUT(v) v.gb = 7; PUT(v)
    v.a = w.r; PUT(v) v = w; v.xz += v.zx; PUT(v) v.ywx *= float3(2, 3, 4); PUT(v)
    v.zy -= 1; PUT(v) v.w /= 4; PUT(v) int4 k = n[i]; k.zw = k.xy; PUT(k)
    k.yx ^= k.wz; PUT(k) k.xyz <<= int3(1, 2, 3); PUT(k)
    k.w++; PUT(k)
}
