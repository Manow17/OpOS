// stage cs
// models 4_0 4_1 5_0 5_1
// Components read in any order and written a few at a time.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float4 a = f[i], b = f[15 - i], r = 0;
    PUT(a.wzyx) PUT(a.xxxx + b.yyzz) PUT(float4(a.zw, b.xy))
    r.y = a.x; PUT(r)
    r.xw = b.zy * a.yy; PUT(r)
    r.zyx = a.xyz + b.w; PUT(r)
    r.wz += a.xx; r.x -= b.y; PUT(r)
    r = r.yzwx * float4(1, 2, 3, 4) + float4(b.x, a.y, 0.5, r.x); PUT(r)
    float3 t = a.yzw; t.xz = t.zx; t.y *= 2; PUT(t.xyzz)
    float2 s = float2(b.w, a.w); s = s.yx - s; PUT(float4(s, r.x, t.y))
    float3x4 m = { a, b, r }; m._m01_m12 = m._m20_m03; m[2].yw = m[0].xz;
    PUT(m[0]) PUT(m[1]) PUT(m[2])
}
