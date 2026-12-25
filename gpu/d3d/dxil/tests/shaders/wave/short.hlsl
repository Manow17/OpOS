// Waves of numbers of 16 bits.
// Groups of four threads: they lie in one wave, whatever its size from 4 on,
// as lanes 0 to 3, and no other thread with them.
// run cs_6_2 -enable-16bit-types
// groups 8 1 1
// out u0:512
ByteAddressBuffer T : register(t0);
RWByteAddressBuffer O : register(u0);

[numthreads(4, 1, 1)]
void main(uint i : SV_DispatchThreadID) {
    uint16_t w = (uint16_t)T.Load(1024 + i * 4); float16_t f = (float16_t)(int)(w & 63);
    O.Store4(i * 16, uint4((uint)WaveActiveSum(w) | (uint)WaveActiveMin(w) << 16, (int)WaveActiveMax((int16_t)w), (uint)asuint16(WaveActiveSum(f)) | (uint)asuint16(WavePrefixSum(f)) << 16, (uint)WaveReadLaneFirst(w) | (uint)WavePrefixProduct(w) << 16));
}
