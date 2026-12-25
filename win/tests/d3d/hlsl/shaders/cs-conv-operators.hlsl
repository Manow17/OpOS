// stage cs
// models 4_0 4_1 5_0 5_1
// What type an operator works in when its sides differ.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a = f[i].x; int b = n[i].x % 1000; uint c = (uint)n[i].y & 255; bool d = n[i].z > 0; PUT(float4(a + b, b + a, a + c, c - a))
    PUT(float4(a + d, d - a, d * a, a * c)) PUT(uint4(b + c, c + b, b - c, c - b)) PUT(uint4(b * c, d + d, d + b, d + c))
    PUT(int4(d - b, -d, d * 5, d * -b)) PUT(uint4(b < c, c > b, a < b, d == b)) PUT(uint4(b == (int)c, a == a + d, d < 1, c >= -1))
    PUT(float4(d ? a : b, d ? c : a, d ? abs(b) : c, d ? d : a))
}
