// stage cs
// models 4_0 4_1 5_0 5_1
// Methods, that see the members and each other.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

struct Box {
    float3 low, high; float3 size() { return high - low; } float volume() { float3 s = size(); return s.x * s.y * s.z; }
    void grow(float by) { low -= by; high += by; } bool holds(float3 p) { return all(p >= low) && all(p <= high); }
    Box moved(float3 by) { Box r; r.low = low + by; r.high = high + by; return r; }
};

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; Box b = { -1, -2, -3, 1, 2, 3 }; PUT(float4(b.size(), b.volume()))
    b.grow(f[i].x * f[i].x); PUT(float4(b.size(), b.volume())) PUT(uint4(b.holds(f[i].xyz), b.holds(0), b.holds(100), 0))
    Box c = b.moved(f[i].yzw); PUT(float4(c.low, c.high.x))
    c.grow(1); PUT(float4(c.low, b.low.x)) PUT(b.moved(1).moved(2).low.xyzz)
    Box d[2] = { b, c }; d[i & 1].grow(2); PUT(d[0].low.xyzz) PUT(d[1].low.xyzz) PUT(d[i & 1].volume())
}
