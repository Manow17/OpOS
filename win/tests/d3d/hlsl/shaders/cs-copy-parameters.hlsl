// stage cs
// models 4_0 4_1 5_0 5_1
// Large values handed about by value stay apart.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct Big { float4 a[3]; uint2 b; };
Big change(Big x, uint k) { x.a[1] *= 2; x.b.y = k; return x; }
void both(Big x, out Big y, inout Big z) { y = x; y.b = z.b; z = x; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; Big p; p.a[0] = f[i]; p.a[1] = f[i ^ 1] + 1; p.a[2] = 1; p.b = i; Big q = change(p, 9); PUT(p.a[1]) PUT(q.a[1]) PUT(uint4(p.b, q.b))
    Big r; both(p, r, q); PUT(r.a[1]) PUT(uint4(r.b, q.b))
    both(q, q, r); PUT(uint4(q.b, r.b)) PUT(change(change(r, 1), 2).a[1])
}
