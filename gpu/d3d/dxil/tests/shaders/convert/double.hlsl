// Doubles to floats and whole numbers, and back.
// One thread a group: with more, WARP gives some conversions of doubles the
// sign of a neighbour.
// run cs_6_0
// groups 32 1 1
// out u0:1536
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(1, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = i < 24 ? T.Load(256 + i * 4) : T.Load(1024 + i * 4), lo, hi, at = i * 48; float f = asfloat(T.Load(512 + i * 4));
    double a = asdouble(T.Load(2048 + i * 4), 0x40000000 + (T.Load(2304 + i * 4) >> 8 & 0x1ffffff) + (i & 1 ? 0x80000000 : 0));
    asuint((double)f, lo, hi); O.Store2(at, uint2(lo, hi)); asuint((double)(int)w, lo, hi); O.Store2(at + 8, uint2(lo, hi)); asuint((double)w, lo, hi); O.Store2(at + 16, uint2(lo, hi));
    O.Store4(at + 24, uint4(asuint((float)a), (int)((double)f * 1.5L), (uint)abs((double)f * 3), (bool)((double)w)));
    O.Store2(at + 40, uint2((uint)(int64_t)(a * 0.25L), (uint)((uint64_t)abs(a) >> 4)));
}
