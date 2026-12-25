// stage cs
// models 4_0 4_1 5_0 5_1
// Comments and broken lines in odd places, __LINE__, #line, #pragma, and tokens that touch.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

#pragma warning(disable : 3206)
#pragma nothing_known

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    uint a = 1; // a comment \
    a = 100;
    PUT(a) /* one
    of many lines */ a /* in the middle */ += /**/ 2; PUT(a) /* // */ a++; PUT(a) // /*
    a = a++ + +1; PUT(a) a = 5; a = a---a; PUT(a) a = 3; uint b = a+++a; PUT(uint4(a, b, 0, 0))
#line 100
    PUT(__LINE__)
#line 7 "other.hlsl"
    PUT(__LINE__) \
    a = 1;
    a=i<<1>>1;PUT(a)a=-i;PUT(a) a = 1.; PUT(a) float c = 1.+.5; PUT(c) PUT(1.f.xxxx) PUT(uint4(1.0f.xx, 2, 3))
}
