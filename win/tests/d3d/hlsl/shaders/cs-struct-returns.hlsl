// stage cs
// models 4_0 4_1 5_0 5_1
// Functions that return structs, of which a member is taken at once.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct R { float a; int3 b; float2 c[2]; };
R make(uint k) { R r; r.a = f[k].x; r.b = n[k].xyz; r.c[0] = f[k].yz; r.c[1] = f[k].wx; return r; }
R change(R r) { r.a *= 2; r.c[0] = r.c[1]; return r; }
R best(R x, R y) { if (x.a > y.a) return x; return y; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(make(i).a, make(i).c[1], 0)) PUT(make(i).b.zyxx)
    R r = change(make(i)); PUT(float4(r.a, r.c[0], r.c[1].y)) PUT(change(change(r)).a)
    r = best(make(i), make(15 - i)); PUT(float4(r.a, r.c[1], 0)) PUT(r.b.xyzz) PUT(make(i).c[i & 1].xyxy) PUT(best(change(r), r).b.xyzz)
    PUT(uint4(make(i).b[i % 3], 0, 0, 0))
}
