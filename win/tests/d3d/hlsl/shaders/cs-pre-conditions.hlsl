// stage cs
// models 4_0 4_1 5_0 5_1
// Conditions of every kind.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

#define A 1
#define B
#define C(x) x
#define D 0x10
static uint r = 0;
#define BIT(k) r |= 1u << k;
void bits() {
#if A
    BIT(0)
#endif
#ifdef B
    BIT(1)
#else
    BIT(31)
#endif
#ifndef B
    BIT(30)
#elif defined(A) && !defined(Z)
    BIT(2)
#elif 1
    BIT(29)
#endif
#if defined A && (A + 1 == 2) && Z == 0
    BIT(3)
#endif
#if D == 16 && D / 4 == 4 && (D & 0x18)
    BIT(4)
#endif
#if 0
#if 1
    BIT(28)
#else
    this is not looked at ) }
#endif
#error not reached
#elif C(1) > 0
    BIT(5)
#endif
#if 1 ? 0 : 1
    BIT(27)
#endif
#if -1 < 0 && 5 / 2 == 2 && !(1 ^ 1) && (3 | 4) == 7
    BIT(6)
#endif
#if 1 || 1 / 1
    BIT(7)
#endif
#ifdef __SHADER_TARGET_MAJOR
    BIT(8)
#endif
#if defined(_NOT_GIVEN)
    BIT(26)
#elif __SHADER_TARGET_MAJOR >= 4
    BIT(9)
#endif
}

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; bits(); PUT(r) }
