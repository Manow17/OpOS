// stage cs
// models 4_0 4_1 5_0 5_1
// Buffers with indices that a loop carries along, and that hang on what was read.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; float4 a = 0; int4 b = 0; [loop] for (uint k = 0; k < 16; k += 2) { a += f[k] * f[k + 1]; b ^= n[(k + i) & 15]; } PUT(a) PUT(b)
    uint x = i; for (uint j = 0; j < 5; j++) x = (uint)n[x & 15].y & 0xff; PUT(x) PUT(f[(uint)n[i].z & 15]) PUT(f[i / 2 + 1]) PUT(f[15 - (i & 3) * 2])
    PUT(float4(f[i].x, f[i ^ 1].y, f[i ^ 2].z, f[i ^ 3].w))
    float t = 0; for (uint l = 0; l < 4; l++) for (uint m = 0; m < 4; m++) t += f[l * 4 + m][l] * (m + 1); PUT(t)
}
