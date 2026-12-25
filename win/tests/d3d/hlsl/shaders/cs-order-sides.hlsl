// stage cs
// models 4_0 4_1 5_0 5_1
// Side effects happen where they stand: both sides of && || ?: are worked out.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

static uint n_ = 0;
bool yes(uint x) { n_ = n_ * 4 + x; return true; }
bool no(uint x) { n_ = n_ * 4 + x; return false; }
uint val(uint x) { n_ = n_ * 4 + x; return x * 100; }

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; bool a = no(1) && yes(2); PUT(uint4(a, n_, 0, 0))
    a = yes(1) || no(3); PUT(uint4(a, n_, 0, 0)) uint b = i & 1 ? val(1) : val(2); PUT(uint4(b, n_, 0, 0))
    n_ = 0; b = val(3) - val(1) * val(2); PUT(uint4(b, n_, 0, 0))
    uint c = 0; a = (i > 3) && (c++ > 0); PUT(uint4(a, c, 0, 0))
    a = (i > 3) || (++c > 5); PUT(uint4(a, c, 0, 0)) uint2 d = i & 2 ? uint2(c++, 1) : uint2(2, c++); PUT(uint4(d, c, 0))
    n_ = 0; uint4 e = uint4(val(1), val(2), val(3), val(1)); PUT(e) PUT(n_)
    n_ = 0; if (no(1) & yes(2) | yes(3)) n_ = n_ * 4 + 1; PUT(n_)
    n_ = 0; b = max(val(1), val(2)) + min(val(3), i); PUT(uint4(b, n_, 0, 0))
}
