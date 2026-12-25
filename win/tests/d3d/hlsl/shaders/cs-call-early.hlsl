// stage cs
// models 4_0 4_1 5_0 5_1
// Returns before the end, from ifs in ifs.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

float a(float x) {
    if (x < -2) return 1; if (x < 0) { if (x < -1) return 2; return 3; } if (x == 0) return 4; else if (x < 2) { x *= 2; if (x > 3) return x; }
    else return 5; x += 100; return x;
}

int b(int x) {
    int r = 0; if (x & 1) { r += 1; if (x & 2) { r += 10; if (x & 4) return r; r += 100; } } else { if (x & 4) return -1; } return r + 1000;
}
void c(inout float x) { if (x > 1) return; x += 1; if (x > 1) return; x += 10; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; PUT(float4(a(f[i].x), a(f[i].y), a(f[i].z), a(f[i].w))) PUT(int4(b(i), b(i + 1), b(n[i].x), b(i >> 1)))
    float4 v = f[i]; c(v.x); c(v.y); c(v.z); c(v.w); PUT(v) PUT(float4(a(-3), a(-1.5), a(-0.5), a(0))) PUT(float4(a(1), a(1.75), a(2), a(i * 0.25)))
}
