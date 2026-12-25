// Four bytes taken apart and put together (6.6).
// run cs_6_6 -enable-16bit-types
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(32, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint w = i < 24 ? T.Load(256 + i * 4) : T.Load(1024 + i * 4); int4 v = (int4)T.Load4(1024 + i * 16) >> 22; if (i & 1) v >>= 2;
    O.Store4(i * 64, unpack_u8u32(w)); O.Store4(i * 64 + 16, unpack_s8s32(w));
    O.Store<uint16_t4>(i * 64 + 32, unpack_u8u16(w)); O.Store<int16_t4>(i * 64 + 40, unpack_s8s16(w));
    O.Store4(i * 64 + 48, uint4((uint)pack_u8((uint4)v), (uint)pack_s8(v), (uint)pack_clamp_u8(v), i & 2 ? (uint)pack_clamp_s8(v) : (uint)pack_clamp_s8((int16_t4)v)));
}
