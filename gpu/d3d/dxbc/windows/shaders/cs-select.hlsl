// stage cs
// models 4_0 4_1 5_0 5_1
// Choices without branches, and two values that change places.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

void order(inout float4 a, inout float4 b) { bool4 c = a > b; float4 t = a; a = c ? b : a; b = c ? t : b; }
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    float4 a = f[i], b = f[15 - i];
    int4 k = n[i];
    PUT(a < b ? a : b)
    PUT(k > 0 ? a : -b)
    PUT((k & 1) ? b : 0)
    PUT(i & 4 ? a : b)
    PUT(a.x < 0 ? 1.0 : a)
    PUT(k < 0 ? -1 : k.wzyx)
    PUT(a.xyxy < 0 ? b.xyxy : a.zwxy == 0 ? 5 : a)
    float4 p = a, q = b;
    order(p, q);
    PUT(p) PUT(q)
    float4 p2 = p.wzyx;
    order(p, p2);
    if (i & 1) { float2 t = p.xy; p.xy = q.zw; q.zw = t; }
    PUT(p) PUT(q)
    int4 r = k, s = n[15 - i];
    [flatten] if (r.x < s.x) { int4 t = r; r = s; s = t; }
    PUT(r) PUT(s)
}
