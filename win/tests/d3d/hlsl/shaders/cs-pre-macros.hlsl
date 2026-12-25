// stage cs
// models 4_0 4_1 5_0 5_1
// Macros with parameters, in each other, joined, made into text, and undefined.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

#define ONE 1
#define ADD(a, b) ((a) + (b))
#define TWICE(x) ADD(x, x)
#define JOIN(a, b) a##b
#define JOIN2(a, b) JOIN(a, b)
#define NAME thing
#define EMPTY
#define LONG(x) \
    (x * 2 + \
     1)
#define SELF SELF_ + 1
#define SELF_ 5
#define f2(x) f[x].xy
#define PAREN (3
#define ARG(x) x

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256;
    int JOIN(ab, cd) = 5; PUT(abcd) int JOIN2(NAME, ONE) = 6; PUT(thing1) PUT(int4(ADD(1, 2) * 3, TWICE(i), TWICE(ADD(1, i)), LONG(3))) PUT(SELF) PUT(EMPTY 5 EMPTY) PUT(f2(i).xyxy) PUT(PAREN + 1)) PUT(int4(ADD((1, 2), 3), ARG(ARG(4)), ARG((5)), 0)) PUT(float4(JOIN(1, 5), JOIN(1, .5), JOIN(ON, E), 0))
#undef ONE
#define ONE 2
    PUT(ONE)
#undef NOT_THERE
#define ADD2 ADD
    PUT(ADD2(3, 4)) int ONEs = 3; PUT(ONEs) PUT(int4(ADD (1, 1), ADD(
        2,
        2), 0, 0))
}
