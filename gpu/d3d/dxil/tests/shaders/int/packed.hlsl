// Several small numbers in one: differences summed, products summed.
// run cs_6_4 -enable-16bit-types
// out u0:2048
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(64, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint4 w = i < 24 ? uint4(T.Load(256 + i * 4), T.Load(256 + (i * 7 + 5) % 24 * 4), T.Load2(1024 + i * 8)) : T.Load4(1024 + i * 16);
    O.Store4(i * 32, msad4(w.x, w.yz, uint4(1, 2, 3, 0xfffffff0)));
    float16_t2 a = float16_t2((int)(w.x & 63) - 32, (int)(w.x >> 8 & 63)), b = float16_t2(w.y & 15, w.y >> 8 & 15);
    O.Store4(i * 32 + 16, uint4(dot4add_u8packed(w.x, w.y, w.z), dot4add_i8packed(w.x, w.y, w.z), asuint(dot2add(a, b, 0.5f)), mad(w.x, w.y, w.z)));
}
