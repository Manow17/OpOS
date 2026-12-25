// Raw buffers in 16 bits.
// run cs_6_2 -enable-16bit-types
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);
struct Mix { float16_t a; uint16_t3 b; uint c; };

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint16_t a = T.Load<uint16_t>(1024 + i * 2); int16_t3 b = T.Load<int16_t3>(1200 + i * 6); float16_t2 c = T.Load<float16_t2>(1600 + i * 4); Mix m = T.Load<Mix>(2048 + i * 12);
    m.b.y = a; O.Store<uint16_t>(i * 32, a); O.Store<uint16_t>(i * 32 + 2, (uint16_t)i); O.Store<int16_t3>(i * 32 + 4, b.zyx); O.Store<uint16_t2>(i * 32 + 12, asuint16(c)); O.Store<Mix>(i * 32 + 16, m);
}
