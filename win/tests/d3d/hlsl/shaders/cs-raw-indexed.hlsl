// stage cs
// models 5_0 5_1
// Offsets that have to be worked out, with sums that could go into the instruction.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint4 a = tr.Load4(i * 16 + 32), b = tr.Load4((i + 1) * 16); PUT(a) PUT(b) PUT(tr.Load((i & 7) * 4 + tr.Load(8) % 16 * 4))
    PUT(uint4(tr.Load(4), tr.Load(i << 2), tr.Load(i * 4 + 4), tr.Load(64 - i * 4)))
    for (uint j = 0; j < 4; j++) o.Store(at + j * 4, tr.Load(j * 4 + i * 4)); at += 16; PUT(asfloat(tr.Load2(i * 8)).xyxy)
}
