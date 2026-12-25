// stage cs
// models 4_0 5_0
// Unsigned literals that fxc works out as doubles: below 0 and beyond 32 bits.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static const uint A = 5, B = 4000000000, C = 0x80000001;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint at = i * 128;
    o.Store4(at, uint4(3u - 5u, A - B, -A, -B));
    o.Store4(at + 16, uint4(B * B, 65537u * 65537u, B * A, C * C));
    o.Store4(at + 32, uint4(-(3u - 5u), 1u - B - B, (A - B) * 2u, B + B));
    o.Store4(at + 48, uint4(7u - 9u - B, 2u * (3u - 4u), 4294967295u + 1u, 0u - 1u));
    // The same of what only the shader knows.
    uint a = A + (n[0].x & 0), b = B + (n[0].x & 0), c = C + (n[0].x & 0);
    o.Store4(at + 64, uint4(a - b, -a, b * b, c * c));
    o.Store4(at + 80, uint4(b + b, a - b - b, -(a - b), b * a));
}
