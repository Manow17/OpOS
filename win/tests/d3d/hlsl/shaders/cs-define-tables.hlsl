// stage cs
// models 4_0 4_1 5_0 5_1
// Tables whose sizes and contents come out of macros and constants.
#include "world.hlsl"

RWByteAddressBuffer o : register(u0);
static uint at;
#define PUT(v) o.Store4(at, asuint(v)); at += 16;

#define COUNT 6
#define ROW(x) x, x + 1, x * 2
static const int size_ = COUNT / 2;
static const int rows[size_][3] = { ROW(1), ROW(5), { ROW(7) } };
static const uint2 dims[COUNT] = { { 1, 2 }, { 3, 4 }, 5, 6, { 7, 8 }, { 9, 10 }, uint2(11, 12) };

[numthreads(8, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    at = i * 256; uint a = i % size_, b = i % COUNT; PUT(int4(rows[a][0], rows[a][1], rows[a][2], rows[2][a])) PUT(uint4(dims[b], dims[COUNT - 1]))
    int t = 0; for (int j = 0; j < size_; j++) for (int k = 0; k < 3; k++) t += rows[j][k] * (j - k); PUT(t)
    bool even[4] = { true, false, true, false }; PUT((uint)even[i & 3])
}
