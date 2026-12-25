// stage cs
// models 5_0 5_1
// Types of a least precision, with values that any precision holds.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

min16float twice(min16float x) { return x * 2; }
min16int4 wrap(min16int4 x) { return x + 1; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; min16float4 a = (min16float4)f[i]; PUT(float4(a + 1)) PUT(float4(a * a)) PUT((float)twice(a.x))
    min16int4 b = (min16int4)(n[i] & 255); PUT(int4(b * 3)) PUT(int4(wrap(b) >> 1))
    min16uint c = i; PUT((uint)(c + 5)) min10float d = 0.5; PUT((float)d) PUT((float)(a.y + f[i].z))
    min12int e = 7; PUT((int)(e * (int)i)) half2 g_ = f[i].xy; PUT(float4(g_, g_ * 2))
    min16float2x2 m = { a }; PUT((float4)mul(m, a.xy).xyxy)
}
