// stage cs
// models 5_0 5_1
// Doubles from and to the other types.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

void put2(double2 d) { uint4 w; asuint(d.x, w.x, w.y); asuint(d.y, w.z, w.w); PUT(w) } // for a double2 at once fxc mixes the words up
static const uint2 odd[16] = {
    { 0, 0 }, { 0, 0x80000000 }, { 0, 0x3fe00000 }, { 0, 0xbff80000 }, { 0xffffffff, 0x3fefffff }, { 0xffc00000, 0x41dfffff },
    { 0, 0x41e00000 }, { 0, 0xc1e00000 }, { 0, 0xc1e80000 }, { 0xffe00000, 0x41efffff }, { 0, 0x41f00000 }, { 0, 0x7ff00000 },
    { 0, 0xfff00000 }, { 0, 0x7ff80000 }, { 0, 0x47f00000 }, { 0x20000001, 0x3ff00000 } };
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    double2 d = asdouble(odd[i].x, odd[i].y);
    d.y = -d.x + 1;
    put2(double2(f[i].x, f[i].y));
    int4 m = max(abs(max(n[i], -0x7fffffff)), 1); // no zeros, and signs that four threads share:
    if (i & 4) m = -m;                     // WARP gives all four that of the first
    put2(double2(m.xy));
    put2(double2((uint2)n[i].zw));
    // Numbers too large, and signs that differ, go wrong there: whole ones below 2^31.
    double2 e = min(abs(d), 2147483646.0L);
    PUT(uint4(int2(e), uint2(e)))
    PUT(int4(int2(-1.0L - e), 0, 0))
    uint2 s = asuint(float2(d));
    s = (s & 0x7fffffff) > 0x7f800000 ? 1 : s;
    PUT(uint4(s, (bool2)d))
    PUT(int4(int(e.x * 0.5L), uint(e.y), int(abs(f[i].x) * 3.0L), uint(abs(m.y) * 1.0L)))
    PUT(asuint(float4(m.x * 0.5L, (uint)n[i].y * 0.25L, f[i].z * 0.1L, 1.0L / 1024 * i)))
}
