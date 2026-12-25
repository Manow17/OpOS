// Whole numbers of 64 bits to floats and doubles, and back, longer and shorter.
// One thread a group: with more, WARP gives some conversions of doubles the
// sign of a neighbour.
// run cs_6_0
// groups 32 1 1
// out u0:1536
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(1, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint l = T.Load(256 + i % 24 * 4), h = T.Load(256 + i * 5 % 24 * 4), lo, hi, at = i * 48; int64_t a = (int64_t)((uint64_t)h << 32 | l); uint64_t b = a; float f = asfloat(T.Load(512 + i * 4)) * 1e10;
    asuint((double)a, lo, hi); O.Store2(at, uint2(lo, hi)); asuint((double)b, lo, hi); O.Store2(at + 8, uint2(lo, hi));
    int64_t s = (int64_t)(int)l + (int64_t)f; uint64_t u = (uint64_t)l * (uint64_t)abs(f * 4);
    O.Store4(at + 16, uint4((uint)s, (uint)(s >> 32), (uint)u, (uint)(u >> 32)));
    O.Store4(at + 32, uint4(asuint((float)a), asuint((float)b), (int)a, (bool)(b >> 32)));
}
