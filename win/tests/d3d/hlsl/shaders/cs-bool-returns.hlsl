// stage cs
// models 4_0 4_1 5_0 5_1
// Conditions in functions, joined in every way.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

bool in_(float v, float lo, float hi) { return v >= lo && v < hi; }
bool odd(int k) { return k & 1; }
bool both(bool a, bool b) { if (!a) return false; return b; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = f[i]; PUT(uint4(in_(a.x, 0, 4), in_(a.y, -4, 0), odd(i), odd(n[i].x)))
    PUT(uint4(both(odd(i), in_(a.x, 0, 8)), both(a.x > 0, a.y > 0) || odd(i >> 1), !both(true, odd(i)), both(odd(3), odd(5))))
    uint k = 0; [loop] while (both(k < 9, !odd(k + i) || k < 4)) k++; PUT(k) PUT(odd(i) + in_(a.z, 0, 9) * 2)
}
