// 16 bits to and from everything else.
// One thread a group: with more, WARP gives some conversions of doubles the
// sign of a neighbour.
// run cs_6_6 -enable-16bit-types
// groups 40 1 1
// out u0:2560
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(1, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = i < 24 ? T.Load(256 + i * 4) : T.Load(1024 + i * 4), at = i * 64, lo, hi; float f = asfloat(T.Load(512 + i * 4)); uint16_t a = (uint16_t)w; int16_t b = (int16_t)w; float16_t h = (float16_t)f, g = asfloat16((uint16_t)(w & 0xbfff));
    O.Store4(at, uint4((uint)a, (int)b, asuint((float)a), asuint((float)b)));
    O.Store4(at + 16, uint4(asuint((float)g), asuint16(h), (uint)asuint16((float16_t)(a & (uint16_t)0x7fff)) | (uint)asuint16((float16_t)b) << 16, (uint)(int)(h * (float16_t)4)));
    O.Store4(at + 32, uint4((uint)(uint16_t)abs(h), (uint)asuint16((float16_t)(int)(w >> 18)) | (uint)(uint16_t)(int16_t)h << 16, (uint)((int64_t)b >> 8), (uint)((uint64_t)a << 8)));
    asuint((double)g, lo, hi); O.Store4(at + 48, uint4(lo, hi, asuint16((float16_t)((double)f * 0.5L)), (uint)(int)(double)b));
}
