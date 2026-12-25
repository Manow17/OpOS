// stage cs
// models 4_0 4_1 5_0 5_1
// Tables in the shader, read by index.
#include "world.hlsl"
RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static const float4 wide[5] = { { 1, 2, 3, 4 }, { -1, 0.5, 0.25, 0 }, { 9, 8, 7, 6 }, { 1e10, -1e-10, 65536, 3 }, { 0.1, 0.2, 0.3, 0.4 } };
static const uint narrow[12] = { 3, 1, 4, 1, 5, 9, 2, 6, 5, 3, 5, 8 };
static const int2 pairs[4] = { { -1, 1 }, { 2, -2 }, { 0x7fffffff, 0x80000000 }, { 5, 6 } };
[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    PUT(wide[i % 5])
    PUT(wide[narrow[i % 12] % 5].wzyx + wide[(i + 1) % 5])
    PUT(uint4(narrow[i % 12], narrow[(i + 5) % 12], narrow[11 - i % 12], narrow[narrow[i % 12]]))
    PUT(int4(pairs[i & 3], pairs[i >> 2]))
    PUT(-abs(wide[(i * 3) % 5]) - 1)
    PUT(f[narrow[i % 12]])
}
