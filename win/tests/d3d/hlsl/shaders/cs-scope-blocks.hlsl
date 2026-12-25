// stage cs
// models 4_0 4_1 5_0 5_1
// Names in inner blocks hide the outer ones, and come back.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static float x = 7;
float use(float x) { { float x = 3; } return x; }
float global() { return x; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float a = 1; { float a = 2; PUT(a) { float a = f[i].x; PUT(a) a = 5; } PUT(a) } PUT(a) PUT(float4(use(4), global(), x, 0))
    float x = 8; PUT(float4(x, global(), 0, 0)) x = 9; PUT(global())
    if (i & 1) { int a = i; a++; x += a; } else { float2 a = f[i].xy; x -= a.x; } PUT(float4(x, a, 0, 0))
    for (int a = 0; a < 3; a++) { x += a; } PUT(float4(x, 0, 0, 0))
    uint i_ = i; { uint i = 3; i_ += i; } PUT(uint4(i_, i, 0, 0))
}
