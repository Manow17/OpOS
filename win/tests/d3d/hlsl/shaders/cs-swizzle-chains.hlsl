// stage cs
// models 4_0 4_1 5_0 5_1
// Parts of parts as places.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 v = f[i]; float4 w = f[15 - i]; v.xyzw.zw = 5; PUT(v)
    v.wzyx.xy = w.xy; PUT(v) v.yzw.yx.x = 9; PUT(v) v.xyz.zyx = w.yzw; PUT(v)
    (v.xy).yx += 1; PUT(v) v.zyx.xz.y *= 2; PUT(v) v = w; v.xy.x = v.zw.y; PUT(v)
    v.rgb.brg = v.abg; PUT(v)
}
