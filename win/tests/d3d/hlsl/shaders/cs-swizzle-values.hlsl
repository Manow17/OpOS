// stage cs
// models 4_0 4_1 5_0 5_1
// Parts of vectors as values, by both sets of names.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; int4 b = n[i]; PUT(a.xxxx) PUT(a.wzyx) PUT(a.yxwz) PUT(a.rgba) PUT(a.abgr) PUT(a.xy.yxyx) PUT(a.zw.xy.yx.xyxy)
    PUT(a.xyz.zzyx.wwyz) PUT(b.wwxx) PUT(b.bgra) PUT(float4(a.x, a.gr, a.w)) PUT((a + 1).wxyz) PUT((a.xy * 2).xxyy) PUT(f[i].zwxy)
    PUT(n[i].yzwx + b.xyzw) PUT(float4(a.xz, b.yw).wzyx)
}
