// stage cs
// models 4_0 4_1 5_0 5_1
// Values change type on the way out of a function.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

int whole(float x) { return x; }
float real(int x) { return x; }
bool some(int x) { return x; }
uint pos(int x) { return x; }
float4 all4(float x) { return x; }
int2 both(float x, bool y) { return int2(x, y); }
float2 cut(float4 x) { return (float2)x; }
int trueish(bool x) { return x ? 2.75 : 1; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(int4(whole(f[i].x), whole(i), whole(f[i].x > 0), whole(-2.75))) PUT(float4(real(f[i].y), real(n[i].x), real(true), real(7.9)))
    PUT(uint4(some(f[i].x * 0.125), some(i), some(0.5), some(-3))) PUT(uint4(pos(-2.5), pos(f[i].z), pos(i), pos(i - 20))) PUT(all4(n[i].y & 7))
    PUT(int4(both(i, i), both(f[i].w, f[i].w))) PUT(cut(f[i]).yxyx) PUT(int4(trueish(i), trueish(0), trueish(0.5), 0))
}
